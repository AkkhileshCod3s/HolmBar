//! The few requests Holmbar makes to the internet, each for something the
//! user asked for (lyrics, weather, wallpapers). No cookies and nothing in
//! Windows' web cache; what is kept, the callers keep in the data folder.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::Foundation::{IAsyncOperation, IAsyncOperationWithProgress, Uri};
use windows::Storage::Streams::{DataReader, InputStreamOptions, UnicodeEncoding};
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior, HttpCookieUsageBehavior};
use windows::Web::Http::{HttpClient, HttpCompletionOption, HttpMethod, HttpRequestMessage, HttpResponseMessage, HttpStringContent};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{Error, HRESULT, HSTRING, Result, RuntimeType};

use crate::log;

const USER_AGENT: &str = "Holmbar";
/// Larger answers are refused.
const MAX_BYTES: u32 = 40 * 1024 * 1024;
/// Larger answers to a post are refused.
const MAX_REPLY: u32 = 2 * 1024 * 1024;
/// A post may take this long from start to its last byte.
const POST_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Net(HttpClient);

impl Net {
    pub fn new() -> Result<Net> {
        let filter = HttpBaseProtocolFilter::new()?;
        filter.SetAllowUI(false)?;
        // Windows' own unpacking fails on the weather service's compressed
        // answers (0x80072F8F: decoding failed), so plain ones are asked for.
        filter.SetAutomaticDecompression(false)?;
        filter.SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies)?;
        let cache = filter.CacheControl()?;
        cache.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
        cache.SetWriteBehavior(HttpCacheWriteBehavior::NoCache)?;
        let client = HttpClient::Create(&filter)?;
        client.DefaultRequestHeaders()?.UserAgent()?.TryParseAdd(&HSTRING::from(USER_AGENT))?;
        Ok(Net(client))
    }

    /// The answer, when the server gave one ("not found" and the like: `None`).
    fn get(&self, url: &str) -> Result<Option<HttpResponseMessage>> {
        let resp = self.0.GetAsync(&Uri::CreateUri(&HSTRING::from(url))?)?.join()?;
        Ok(resp.IsSuccessStatusCode()?.then_some(resp))
    }

    pub fn json(&self, url: &str) -> Result<Option<serde_json::Value>> {
        let Some(resp) = self.get(url)? else { return Ok(None) };
        let body = resp.Content()?.ReadAsStringAsync()?.join()?;
        Ok(serde_json::from_str(&body.to_string_lossy()).ok())
    }

    /// The status and body of a POST, even for 4xx and 5xx answers, so the
    /// caller can read what the server said. `None` when the body is over 2 MB.
    /// Only a network failure or running out of time is an error.
    pub fn post_json(&self, url: &str, headers: &[(String, String)], body: &str) -> Result<Option<(u16, String)>> {
        self.post_json_with_timeout(url, headers, body, POST_TIMEOUT)
    }

    /// Voice uses a shorter deadline than long conversations in the Chat tab.
    pub fn post_json_with_timeout(&self, url: &str, headers: &[(String, String)], body: &str, timeout: Duration) -> Result<Option<(u16, String)>> {
        let deadline = Instant::now() + timeout;
        let content = HttpStringContent::CreateFromStringWithEncodingAndMediaType(
            &HSTRING::from(body),
            UnicodeEncoding::Utf8,
            &HSTRING::from("application/json"),
        )?;
        let request = HttpRequestMessage::Create(&HttpMethod::Post()?, &Uri::CreateUri(&HSTRING::from(url))?)?;
        for (name, value) in headers {
            request.Headers()?.Insert(&HSTRING::from(name.as_str()), &HSTRING::from(value.as_str()))?;
        }
        request.SetContent(&content)?;
        // Only the headers first: the body is read below, a piece at a time.
        let op = self.0.SendRequestWithOptionAsync(&request, HttpCompletionOption::ResponseHeadersRead)?;
        let resp = wait_until(deadline, &op)?;
        let status = resp.StatusCode()?.0;
        // Refused before reading, when the server says how long it is.
        let said = resp.Content()?.Headers()?.ContentLength().ok().and_then(|n| n.Value().ok());
        if said.is_some_and(|n| n > u64::from(MAX_REPLY)) {
            return Ok(None);
        }
        let op = resp.Content()?.ReadAsInputStreamAsync()?;
        let stream = wait_until(deadline, &op)?;
        let reader = DataReader::CreateDataReader(&stream)?;
        reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
        let got = read_capped(
            || {
                let op = reader.LoadAsync(PIECE)?;
                let n = wait_op(deadline, &op)?;
                let mut piece = vec![0u8; n as usize];
                reader.ReadBytes(&mut piece)?;
                Ok(piece)
            },
            MAX_REPLY,
        )?;
        Ok(reply(status, got))
    }

    pub fn bytes(&self, url: &str) -> Result<Option<Vec<u8>>> {
        self.bytes_up_to(url, MAX_BYTES)
    }

    /// The answer's bytes, when there are at most `most` of them.
    pub fn bytes_up_to(&self, url: &str, most: u32) -> Result<Option<Vec<u8>>> {
        // Only the headers first: the body is read below, a piece at a time.
        let resp = self.0.GetWithOptionAsync(&Uri::CreateUri(&HSTRING::from(url))?, HttpCompletionOption::ResponseHeadersRead)?.join()?;
        if !resp.IsSuccessStatusCode()? {
            return Ok(None);
        }
        // Refused before reading, when the server says how long it is.
        let said = resp.Content()?.Headers()?.ContentLength().ok().and_then(|n| n.Value().ok());
        if said.is_some_and(|n| n > u64::from(most)) {
            return Ok(None);
        }
        let reader = DataReader::CreateDataReader(&resp.Content()?.ReadAsInputStreamAsync()?.join()?)?;
        reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
        read_capped(
            || {
                let n = reader.LoadAsync(PIECE)?.join()?;
                let mut piece = vec![0u8; n as usize];
                reader.ReadBytes(&mut piece)?;
                Ok(piece)
            },
            most,
        )
    }
}

/// How much of an answer is read at a time.
const PIECE: u32 = 64 * 1024;

/// Waits for `register`'s callback to signal the end until `deadline`. Out of
/// time, `cancel` is called and the wait fails. The result is taken here, after
/// the signal, not in the callback, since some answers (streams) can't cross
/// threads.
fn wait_signal<T>(
    deadline: Instant,
    register: impl FnOnce(mpsc::Sender<()>) -> Result<()>,
    results: impl FnOnce() -> Result<T>,
    cancel: impl FnOnce(),
) -> Result<T> {
    let (tx, rx) = mpsc::channel();
    register(tx)?;
    let left = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(left) {
        Ok(()) => results(),
        Err(RecvTimeoutError::Timeout) => {
            cancel();
            // HRESULT_FROM_WIN32(ERROR_TIMEOUT)
            Err(Error::from_hresult(HRESULT(0x800705B4u32 as i32)))
        }
        Err(RecvTimeoutError::Disconnected) => Err(Error::from_hresult(HRESULT(0x80004005u32 as i32))),
    }
}

fn wait_until<T: RuntimeType + 'static, P: RuntimeType + 'static>(
    deadline: Instant,
    op: &IAsyncOperationWithProgress<T, P>,
) -> Result<T> {
    wait_signal(deadline, |tx| op.when(move |_| { let _ = tx.send(()); }), || op.GetResults(), || { let _ = op.Cancel(); })
}

fn wait_op<T: RuntimeType + 'static>(deadline: Instant, op: &IAsyncOperation<T>) -> Result<T> {
    wait_signal(deadline, |tx| op.when(move |_| { let _ = tx.send(()); }), || op.GetResults(), || { let _ = op.Cancel(); })
}

/// The status and text of an answer, unless it was over the cap.
fn reply(status: i32, body: Option<Vec<u8>>) -> Option<(u16, String)> {
    let code = u16::try_from(status).ok()?;
    Some((code, String::from_utf8_lossy(&body?).into_owned()))
}

/// The pieces `next` gives until an empty one, or `None` as soon as they
/// come to more than `most` bytes (the rest is never read).
fn read_capped(mut next: impl FnMut() -> Result<Vec<u8>>, most: u32) -> Result<Option<Vec<u8>>> {
    let mut out = Vec::new();
    loop {
        let piece = next()?;
        if piece.is_empty() {
            return Ok(Some(out));
        }
        out.extend_from_slice(&piece);
        if out.len() > most as usize {
            return Ok(None);
        }
    }
}

/// Runs `job` on a thread of its own, ready for `Net`.
pub fn spawn(name: &str, job: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        job();
    });
    if let Err(e) = spawned {
        log::debug(&format!("{name} thread failed: {e}"));
    }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_too_long_is_given_up_without_reading_the_rest() {
        let mut asked = 0;
        let got = read_capped(
            || {
                asked += 1;
                Ok(vec![7u8; 4])
            },
            10,
        );
        assert_eq!(got.unwrap(), None);
        assert_eq!(asked, 3, "stopped at the chunk that went over");
        let mut parts = vec![vec![1u8, 2], vec![3], vec![]].into_iter();
        assert_eq!(read_capped(|| Ok(parts.next().unwrap_or_default()), 3).unwrap(), Some(vec![1, 2, 3]), "exactly the most is fine");
    }

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(url_encode("AC/DC & Me ü"), "AC%2FDC%20%26%20Me%20%C3%BC");
        assert_eq!(url_encode("a-b_c.d~"), "a-b_c.d~");
    }

    #[test]
    fn a_post_answer_keeps_its_status_and_text_whatever_the_status() {
        let err = b"{\"error\":\"rate limited\"}".to_vec();
        assert_eq!(reply(429, Some(err)), Some((429, "{\"error\":\"rate limited\"}".to_string())));
        assert_eq!(reply(200, None), None, "an answer over the cap is given up");
        assert_eq!(reply(200, Some(vec![0xff, b'a'])), Some((200, "\u{fffd}a".to_string())), "odd bytes do not panic");
    }
}
