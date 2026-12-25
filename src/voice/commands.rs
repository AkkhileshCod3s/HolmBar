//! Pure functions for matching wake words, parsing spoken commands, and finding app names.

/// Only this phrase can arm Windows speech. Sherpa also checks it acoustically.
pub const WAKE_WORDS: &[&str] = &["hey eva"];

const OPEN_VERBS: &[&str] = &["open", "launch", "start", "run"];
const CLOSE_VERBS: &[&str] = &["close", "quit", "exit", "stop"];
const OPEN_PHRASES: &[&str] = &["open up", "start up", "launch up", "bring up", "fire up", "boot up"];
const CLOSE_PHRASES: &[&str] = &["shut down", "close out", "exit out of", "exit out", "turn off"];
const FILLER_WORDS: &[&str] = &["please", "the", "app", "application", "program", "my", "me", "now"];
const LEADING_NOISE: &[&str] = &[
    "am can you",
    "um can you",
    "can you just",
    "just",
    "i want you to",
    "i would like to",
    "could you please",
    "would you please",
    "can you please",
    "will you please",
    "i want to",
    "i need to",
    "could you",
    "would you",
    "can you",
    "will you",
    "kindly",
    "please just",
    "bhai",
    "mere liye",
    "yaar",
    "zara",
    "umm",
    "hmm",
    "please",
    "hey",
    "hello",
    "hi",
    "okay",
    "ok",
    "um",
    "uh",
    "er",
    "ah",
];
/// Words inside a target phrase that indicate a general AI / coding question
/// rather than a request to open or close a Windows application.
const NON_APP_HINTS: &[&str] = &[
    "python",
    "javascript",
    "java",
    "cpp",
    "rust",
    "program",
    "script",
    "code to",
    "algorithm",
    "function",
    "explain",
    "explaining",
    "how to",
    "what is",
    "why",
    "example",
    "equation",
    "question",
    "sentence",
    "story",
    "essay",
    "poem",
    "joke",
    "timer",
    "alarm",
    "reminder",
    "weather",
    "news",
];

/// What the user asked to do with a named app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Open(String),
    Close(String),
}

/// The outcome of matching a spoken app name against the available names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    Found(usize),
    Ambiguous(Vec<usize>),
    NotFound,
}

/// Lowercases text and turns punctuation and runs of whitespace into single spaces.
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    // Keep C++, Notepad++ and their plain names distinct.
    let text = text.replace("++", " plus plus ");
    for c in text.chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// True if `norm` equals `phrase` or starts with `phrase` on a word boundary.
fn starts_with_phrase<'a>(norm: &'a str, phrase: &str) -> Option<&'a str> {
    if norm == phrase {
        Some("")
    } else {
        norm.strip_prefix(phrase)
            .and_then(|rest| rest.strip_prefix(' '))
    }
}

/// True when the normalised text is one of `WAKE_WORDS` or begins with one.
pub fn is_wake(text: &str) -> bool {
    let norm = normalise(text);
    WAKE_WORDS
        .iter()
        .any(|wake| starts_with_phrase(&norm, wake).is_some())
}

/// Strips leading wake words and filler words so the command verb sits at the front.
fn strip_leading_noise(mut rest: &str) -> &str {
    loop {
        let mut changed = false;
        for wake in WAKE_WORDS {
            if let Some(after) = starts_with_phrase(rest, wake) {
                rest = after;
                changed = true;
                break;
            }
        }
        if !changed {
            for phrase in LEADING_NOISE {
                if let Some(after) = starts_with_phrase(rest, phrase) {
                    rest = after;
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            for word in FILLER_WORDS {
                if let Some(after) = starts_with_phrase(rest, word) {
                    rest = after;
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
    rest
}

/// Removes filler words from the target name while preserving word order.
fn clean_target(rest: &str) -> String {
    let trimmed = rest
        .strip_suffix(" for me")
        .or_else(|| rest.strip_suffix(" right now"))
        .or_else(|| rest.strip_suffix(" please"))
        .unwrap_or(rest);
    trimmed
        .split(' ')
        .filter(|w| !w.is_empty() && !FILLER_WORDS.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// True when `target` looks like a question or coding request instead of an app name.
fn looks_like_non_app_request(target: &str) -> bool {
    if target.split(' ').count() > 5 {
        return true;
    }
    // Single-word targets are almost always app names (e.g. "open chrome").
    if !target.contains(' ') {
        return false;
    }
    NON_APP_HINTS
        .iter()
        .any(|hint| target == *hint || target.contains(hint))
}

/// A clipped verb, hesitation or garbled app request should not go to chat.
pub fn clear_request(words: &str) -> bool {
    if parse(words).is_some() {
        return true;
    }
    let rest = strip_leading_noise(words);
    if rest.is_empty() || OPEN_VERBS.contains(&rest) || CLOSE_VERBS.contains(&rest) {
        return false;
    }
    if rest.split_whitespace().count() == 1 {
        return rest.len() >= 3 && !["and", "but", "yes", "no", "khol", "band", "what", "why", "how"].contains(&rest)
            && !rest.starts_with("close") && !rest.starts_with("open");
    }
    !rest.ends_with(" and") && !rest.ends_with(" the")
}

#[test]
fn incomplete_requests_are_not_questions() {
    for phrase in ["", "um", "please open", "close", "hey eva", "uh please", "closegrown"] {
        assert!(!clear_request(phrase));
    }
    assert!(clear_request("what is a rainbow"));
}

/// A garbled command can look like a few words of free-form dictation.
/// In that case ask again locally instead of sending the fragment to chat.
pub fn unclear_action(words: &str) -> bool {
    let parts: Vec<_> = words.split_whitespace().collect();
    let Some(&first) = parts.first() else { return true };
    if matches!(first, "what" | "where" | "when" | "why" | "how" | "who" | "which" | "is" | "does"
        | "can" | "should" | "could" | "explain" | "translate" | "describe" | "tell" | "write")
        || parts.contains(&"vs") || parts.contains(&"versus") {
        return false;
    }
    let last = *parts.last().unwrap();
    if matches!(last, "karo" | "khol" | "coldo" | "bangaro" | "bungaro") {
        return true;
    }
    if parts.len() > 6 { return false; }
    let verb = |w: &str| OPEN_VERBS.contains(&w) || CLOSE_VERBS.contains(&w);
    if matches!(first, "opened" | "closed" | "opening" | "closing" | "launched" | "started") ||
        (!verb(first) && parts.iter().any(|w| verb(w))) {
        return true;
    }
    let app_first = APP_ALIASES.iter().any(|&(alias, _)| alias == first);
    app_first && (parts.len() == 1 || parts.len() <= 3 &&
        (last.starts_with("band") || last.starts_with("khol") || last.ends_with("do") || last.ends_with("aro") || last.ends_with("mo")))
}

/// Parses a spoken phrase into an open or close command, or `None` if unrecognised.
pub fn parse(text: &str) -> Option<Command> {
    let norm = normalise(text);
    let rest = strip_leading_noise(&norm);
    if rest.is_empty() {
        return None;
    }
    let hindi = rest.strip_suffix(" please").unwrap_or(rest);
    for (verb, open) in [
        ("khol do", true), ("khol", true), ("khol dijiye", true), ("chala do", true), ("open kar", true), ("kholo", true), ("kholna", true), ("khol de", true),
        ("open karo", true), ("open kar do", true), ("chalao", true),
        ("band kar do", false), ("band kardo", false), ("band karna", false), ("band kijiye", false), ("close kar", false), ("band karo", false), ("band kar", false),
        ("close karo", false), ("close kar do", false),
    ] {
        if let Some(target) = hindi.strip_suffix(verb).and_then(|s| s.strip_suffix(' ')) {
            let name = clean_target(target);
            if !name.is_empty() && !looks_like_non_app_request(&name) {
                return Some(if open { Command::Open(name) } else { Command::Close(name) });
            }
        }
    }
    for (prefix,open) in [("kholo ",true),("khol do ",true),("band karo ",false),("band kar do ",false)] {
        if let Some(name) = hindi.strip_prefix(prefix) {
            return Some(if open {Command::Open(name.into())} else {Command::Close(name.into())});
        }
    }
    let (is_open, raw_target) = if let Some(t) = OPEN_PHRASES.iter().find_map(|p| starts_with_phrase(rest, p)) {
        (true, t)
    } else if let Some(t) = CLOSE_PHRASES.iter().find_map(|p| starts_with_phrase(rest, p)) {
        (false, t)
    } else {
        let (verb, t) = rest.split_once(' ')?;
        if OPEN_VERBS.contains(&verb) {
            (true, t)
        } else if CLOSE_VERBS.contains(&verb) {
            (false, t)
        } else {
            return None;
        }
    };
    let target = clean_target(raw_target);
    if target.is_empty() || looks_like_non_app_request(&target) {
        return None;
    }
    if is_open {
        Some(Command::Open(target))
    } else {
        Some(Command::Close(target))
    }
}

/// Only intact words can identify an app. A partial name can ask for
/// clarification, but can't authorize launching or closing a different app.
fn score_match(query: &str, name: &str) -> u32 {
    if name == query {
        return 1000;
    }
    if query.contains(' ') {
        let mut words = query.split_whitespace().collect::<Vec<_>>();
        let mut other = name.split_whitespace().collect::<Vec<_>>();
        words.sort_unstable();
        other.sort_unstable();
        if words == other {
            return 950;
        }
    }
    if starts_with_phrase(name, query).is_some() {
        return 900;
    }
    0
}

/// Common spoken aliases mapped to the normalised app name Windows lists.
const APP_ALIASES: &[(&str, &str)] = &[
    ("note pad", "notepad"),
    // Browsers
    ("chrome", "google chrome"),
    ("google chrome", "google chrome"),
    ("edge", "microsoft edge"),
    ("ms edge", "microsoft edge"),
    ("firefox", "mozilla firefox"),
    ("mozilla", "mozilla firefox"),
    ("brave", "brave"),
    ("brave browser", "brave"),
    ("opera", "opera"),
    // Editors & Dev Tools
    ("vscode", "visual studio code"),
    ("vs code", "visual studio code"),
    ("code", "visual studio code"),
    ("visual studio code", "visual studio code"),
    ("vs", "visual studio"),
    ("notepad plus plus", "notepad++"),
    ("notepadpp", "notepad++"),
    ("sublime", "sublime text"),
    ("intellij", "intellij idea"),
    ("pycharm", "pycharm"),
    ("android studio", "android studio"),
    ("windows terminal", "terminal"),
    ("wt", "terminal"),
    ("cmd", "command prompt"),
    ("command line", "command prompt"),
    ("ps", "powershell"),
    ("power shell", "powershell"),
    // Microsoft Office & Productivity
    ("word", "microsoft word"),
    ("ms word", "microsoft word"),
    ("excel", "microsoft excel"),
    ("ms excel", "microsoft excel"),
    ("powerpoint", "microsoft powerpoint"),
    ("power point", "microsoft powerpoint"),
    ("ms powerpoint", "microsoft powerpoint"),
    ("ppt", "microsoft powerpoint"),
    ("outlook", "microsoft outlook"),
    ("onenote", "microsoft onenote"),
    ("one note", "microsoft onenote"),
    ("teams", "microsoft teams"),
    ("ms teams", "microsoft teams"),
    ("adobe reader", "adobe acrobat"),
    ("acrobat", "adobe acrobat"),
    // Communication & Media
    ("whats app", "whatsapp"),
    ("whatsapp", "whatsapp"),
    ("discord", "discord"),
    ("telegram", "telegram"),
    ("slack", "slack"),
    ("zoom", "zoom"),
    ("spotify", "spotify"),
    ("vlc", "vlc media player"),
    ("obs", "obs studio"),
    ("steam", "steam"),
    ("epic", "epic games launcher"),
    ("epic games", "epic games launcher"),
    // Windows Built-ins
    ("explorer", "file explorer"),
    ("windows explorer", "file explorer"),
    ("files", "file explorer"),
    ("my computer", "file explorer"),
    ("this pc", "file explorer"),
    ("settings", "settings"),
    ("windows settings", "settings"),
    ("system settings", "settings"),
    ("calc", "calculator"),
    ("windows calculator", "calculator"),
    ("calculator", "calculator"),
    ("paint", "paint"),
    ("ms paint", "paint"),
    ("mspaint", "paint"),
    ("taskmgr", "task manager"),
    ("task manager", "task manager"),
    ("snipping tool", "snipping tool"),
    ("screenshot", "snipping tool"),
    ("control panel", "control panel"),
];

/// Resolves a normalised spoken app query through `APP_ALIASES` if one matches.
pub fn resolve_alias(query: &str) -> &str {
    let norm = query.trim();
    APP_ALIASES
        .iter()
        .find_map(|(alias, target)| (*alias == norm).then_some(*target))
        .unwrap_or(norm)
}

/// Finds the best matching index in `names` for `query`.
/// Equal scores always need clarification.
pub fn best_match(query: &str, names: &[String]) -> Match {
    let empty: Vec<&[String]> = vec![&[]; names.len()];
    best_match_with_hints(query, names, &empty)
}

/// Same as `best_match`, but also checks optional alternate names per entry
/// (such as an executable stem like `chrome` or `WINWORD`).
pub fn best_match_with_hints(query: &str, names: &[String], hints: &[&[String]]) -> Match {
    let norm_query = normalise(query);
    if norm_query.is_empty() {
        return Match::NotFound;
    }
    let aliased = normalise(resolve_alias(&norm_query));
    // Also score against the query with spaces removed so "vs code" matches "vscode" and vice versa.
    let compact_query = norm_query.replace(' ', "");

    let mut best_score = 0;
    let mut best_indices = Vec::new();

    for (i, raw_name) in names.iter().enumerate() {
        let mut score = 0u32;
        let extra = hints.get(i).copied().unwrap_or(&[]);
        for candidate in std::iter::once(raw_name).chain(extra.iter()) {
            let norm_name = normalise(candidate);
            let direct = score_match(&norm_query, &norm_name);
            let s_alias = if aliased != norm_query {
                score_match(&aliased, &norm_name)
            } else {
                0
            };
            let s_compact = if compact_query.len() >= 4 && norm_name.replace(' ', "") == compact_query {
                950
            } else {
                0
            };
            // AppsFolder "Google Chrome" and App Paths "chrome.exe" can
            // refer to the same program. Prefer its exact canonical name.
            let canonical = if aliased != norm_query && norm_name == aliased && candidate == raw_name { 1100 } else { 0 };
            score = score.max(direct).max(s_alias).max(s_compact).max(canonical);
        }
        if score == 0 {
            continue;
        }
        if score > best_score {
            best_score = score;
            best_indices.clear();
            best_indices.push(i);
        } else if score == best_score {
            best_indices.push(i);
        }
    }

    match best_indices.as_slice() {
        [] => Match::NotFound,
        [_] if best_score == 900 => Match::NotFound,
        [only] => Match::Found(*only),
        _ => Match::Ambiguous(best_indices),
    }
}

/// How many command phrases the recogniser is given at most; a big list can
/// fail to compile, and then the worker retries with fewer.
pub const PHRASE_CAP: usize = 1000;

/// The list-constraint phrases for one command round: "open <app>" for
/// installed and running apps, "close <app>" for running ones. Names go
/// through the same normaliser as spoken text, running apps come first, and
/// repeats are dropped; at most `cap` phrases come back.
pub fn command_phrases(installed: &[String], running: &[String], cap: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut add = |verb: &str, name: &str| {
        let name = normalise(name);
        if name.is_empty() || out.len() >= cap {
            return;
        }
        let phrase = format!("{verb} {name}");
        if seen.insert(phrase.clone()) {
            out.push(phrase);
        }
    };
    for name in running {
        add("open", name);
        add("close", name);
    }
    for name in installed {
        add("open", name);
    }
    // Include common spoken aliases when the matching app is installed or running.
    // Running apps' aliases come first; short aliases are skipped unless they are
    // the app's whole name.
    let matches_any = |list: &[String], alias: &str, target: &str| {
        let alias_norm = normalise(alias);
        let too_short = alias_norm.chars().filter(|c| c.is_alphanumeric()).count() < 3;
        list.iter().any(|n| {
            let norm = normalise(n);
            if too_short {
                norm == alias_norm
            } else {
                norm == normalise(target)
            }
        })
    };
    for &(alias, target) in APP_ALIASES {
        if matches_any(running, alias, target) {
            add("open", alias);
            add("close", alias);
        }
    }
    for &(alias, target) in APP_ALIASES {
        if matches_any(installed, alias, target) {
            add("open", alias);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn every_wake_word_is_recognised_alone_or_at_the_start() {
        for wake in WAKE_WORDS {
            assert!(is_wake(wake), "expected '{wake}' to wake");
            assert!(
                is_wake(&format!("{wake}, open chrome!")),
                "expected '{wake}, open chrome!' to wake"
            );
        }
        assert!(is_wake("  Hey Eva!  "));
        for no in ["hey holmbar", "home bar", "eva", "hey", "hey evan", "they evaluate"] {
            assert!(!is_wake(no));
        }
        assert!(!is_wake("holmbaron open chrome"));
        assert!(!is_wake("say holmbar"));
        assert!(!is_wake("open chrome"));
    }

    #[test]
    fn every_open_and_close_verb_is_parsed() {
        for verb in ["open", "launch", "start", "run"] {
            assert_eq!(
                parse(&format!("{verb} notepad")),
                Some(Command::Open("notepad".into())),
                "verb '{verb}' should parse as Open"
            );
        }
        for verb in ["close", "quit", "exit", "stop"] {
            assert_eq!(
                parse(&format!("{verb} spotify")),
                Some(Command::Close("spotify".into())),
                "verb '{verb}' should parse as Close"
            );
        }
    }

    #[test]
    fn an_open_request_with_filler_words_is_understood() {
        assert_eq!(
            parse("Hey Eva, can you please open the Chrome app?"),
            Some(Command::Open("chrome".into()))
        );
        assert_eq!(
            parse("please close the Spotify app"),
            Some(Command::Close("spotify".into()))
        );
        assert_eq!(
            parse("Hey Eva, launch visual studio code"),
            Some(Command::Open("visual studio code".into()))
        );
    }

    #[test]
    fn an_unknown_phrase_or_missing_name_returns_none() {
        assert_eq!(parse("what is the weather today"), None);
        assert_eq!(parse("holmbar"), None);
        assert_eq!(parse("open"), None);
        assert_eq!(parse("please open the app"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn chrome_matches_google_chrome() {
        let apps = names(&["Microsoft Edge", "Google Chrome", "Notepad"]);
        assert_eq!(best_match("chrome", &apps), Match::Found(1));
    }

    #[test]
    fn microsoft_is_ambiguous_between_edge_and_excel() {
        let apps = names(&["Microsoft Edge", "Microsoft Excel", "Google Chrome"]);
        assert_eq!(best_match("microsoft", &apps), Match::Ambiguous(vec![0, 1]));
    }

    #[test]
    fn exact_match_beats_starts_with_and_contains() {
        let apps = names(&[
            "Google Chrome Canary",
            "My Google Chrome",
            "Google Chrome",
        ]);
        assert_eq!(best_match("google chrome", &apps), Match::Found(2));
    }

    #[test]
    fn partial_names_never_authorize_an_action() {
        let apps = names(&["My Edge Browser", "Edge"]);
        assert_eq!(best_match("edge", &apps), Match::Found(1));

        assert_eq!(best_match("chrome", &names(&["Chrome Passwords"])), Match::NotFound);
        let apps2 = names(&["My Edge Browser", "Edge Browser"]);
        assert_eq!(best_match("edge", &apps2), Match::NotFound);
    }

    #[test]
    fn token_overlap_matches_reordered_words() {
        let apps = names(&["Microsoft Edge", "Microsoft Excel"]);
        assert_eq!(best_match("edge microsoft", &apps), Match::Found(0));
    }

    #[test]
    fn common_app_aliases_match_installed_names() {
        let apps = names(&["Visual Studio Code", "Google Chrome", "File Explorer"]);
        assert_eq!(best_match("vscode", &apps), Match::Found(0));
        assert_eq!(best_match("vs code", &apps), Match::Found(0));
        assert_eq!(best_match("explorer", &apps), Match::Found(2));
        let p = command_phrases(&apps, &names(&["Google Chrome"]), PHRASE_CAP);
        assert!(p.contains(&"open vscode".to_string()));
        assert!(p.contains(&"open vs code".to_string()));
        assert!(p.contains(&"close chrome".to_string()));
    }

    #[test]
    fn casual_and_hinglish_commands_need_an_unambiguous_target() {
        for text in ["hey eva um please open chrome", "zara chrome khol do", "Chrome open karo please"] {
            assert_eq!(parse(text), Some(Command::Open("chrome".into())));
        }
        assert_eq!(parse("yaar chrome band kar do"), Some(Command::Close("chrome".into())));
        for query in ["chr", "chrome tomorrow", "google", "notepad", "é"] {
            assert_eq!(best_match(query, &names(&["Google Chrome", "Notepad++", "École"])), Match::NotFound);
        }
        assert_eq!(best_match("notepad plus plus", &names(&["Notepad", "Notepad++"])), Match::Found(1));
    }

    #[test]
    fn gibberish_returns_not_found() {
        let apps = names(&["Google Chrome", "Microsoft Edge", "Notepad"]);
        assert_eq!(best_match("zxqvjk", &apps), Match::NotFound);
        assert_eq!(best_match("", &apps), Match::NotFound);
    }

    #[test]
    fn phrases_are_normalised_and_running_apps_come_first() {
        let installed = names(&["Notepad++", "Visual Studio Code"]);
        let running = names(&["Google Chrome"]);
        let p = command_phrases(&installed, &running, PHRASE_CAP);
        assert_eq!(
            p,
            [
                "open google chrome",
                "close google chrome",
                "open notepad plus plus",
                "open visual studio code",
                "open chrome",
                "close chrome",
                "open vscode",
                "open vs code",
                "open code",
                "open notepadpp",
            ]
        );
    }

    #[test]
    fn a_running_app_that_is_installed_says_open_once() {
        let installed = names(&["Spotify", "Spotify"]);
        let running = names(&["Spotify"]);
        assert_eq!(command_phrases(&installed, &running, PHRASE_CAP), ["open spotify", "close spotify"]);
    }

    #[test]
    fn phrases_stop_at_the_cap() {
        let installed: Vec<String> = (0..300).map(|i| format!("App {i}")).collect();
        let running = names(&["First"]);
        let p = command_phrases(&installed, &running, 5);
        assert_eq!(p.len(), 5);
        assert_eq!(&p[..2], ["open first", "close first"]);
    }
}

/// Return an index, never a shell string. The flag requires explicit confirmation.
pub fn select(query: &str, names: &[String], hints: &[&[String]]) -> Option<(usize, bool)> {
    let (ids, check) = candidates(query, names, hints);
    match ids.as_slice() {
        [i] => Some((*i, check)),
        _ => None,
    }
}

/// Keep ties for the chooser. Only complete names, registered aliases and
/// executable stems are strong enough to act on without a click.
pub fn candidates(query: &str, names: &[String], hints: &[&[String]]) -> (Vec<usize>, bool) {
    let key = normalise(query);
    if key.is_empty() {
        return (vec![], true);
    }
    let alias = normalise(resolve_alias(&key));
    // Several shortcuts may share a launcher. An explicit product name
    // outranks another entry's internal launcher hint.
    let products: Vec<_> = names.iter().enumerate().filter_map(|(i, name)| {
        let n = normalise(name);
        (n == key || n == alias).then_some(i)
    }).collect();
    if !products.is_empty() {
        return (products, false);
    }
    let exact: Vec<_> = names.iter().enumerate().filter_map(|(i, name)| {
        std::iter::once(name).chain(hints.get(i).copied().unwrap_or(&[])).any(|candidate| {
            let n = normalise(candidate);
            n == key || n == alias
        }).then_some(i)
    }).collect();
    if !exact.is_empty() {
        return (exact, false);
    }
    match best_match_with_hints(&key, names, hints) {
        Match::Found(i) => return (vec![i], true),
        Match::Ambiguous(ids) => return (ids, true),
        Match::NotFound => {}
    }
    let key = key.replace(' ', "");
    if !(4..=48).contains(&key.len()) || !key.is_ascii() {
        return (vec![], true);
    }
    let mut scored = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let canonical = normalise(name);
        let alias = APP_ALIASES.iter().filter(|(_, target)| *target == canonical).map(|(alias, _)| *alias);
        let mut score = usize::MAX;
        for candidate in std::iter::once(canonical.as_str())
            .chain(alias)
            .chain(hints.get(i).into_iter().flat_map(|list| list.iter().map(String::as_str)))
        {
            let candidate = normalise(candidate).replace(' ', "");
            if !candidate.is_ascii() || candidate.len().abs_diff(key.len()) > 2 {
                continue;
            }
            let distance = edits(key.as_bytes(), candidate.as_bytes());
            if distance <= 2 && distance * 3 <= candidate.len().max(key.len()) {
                score = score.min(distance);
            }
        }
        if score != usize::MAX {
            scored.push((score, i));
        }
    }
    scored.sort_unstable();
    let best = scored.first().map(|pair| pair.0);
    (scored.into_iter().take_while(|(score, _)| Some(*score) == best).map(|(_, i)| i).collect(), true)
}

/// Compare app identities, not raw transcripts. A clipped secondary name
/// may support a strong primary match but can never authorize an action.
pub fn corroborates(other: &Command, index: usize, names: &[String], hints: &[&[String]]) -> bool {
    let (Command::Open(name) | Command::Close(name)) = other;
    select(name, names, hints).is_some_and(|(i, _)| i == index)
}

fn edits(a: &[u8], b: &[u8]) -> usize {
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = (prev + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[b.len()]
}

#[test]
fn installed_names_and_corrections_have_different_permissions() {
    let names = ["Notepad", "Google Chrome", "My Research Tool", "Calculator"].map(String::from);
    let collision = ["Chrome".into(), "Google Chrome".into()];
    assert_eq!(candidates("chrome", &collision, &[]).0, [0, 1]);
    assert_eq!(select("chrome", &collision, &[]), None);
    assert_eq!(select("winword", &["Word".into()], &[&["winword".into()]]), Some((0, false)));
    assert!(corroborates(&Command::Open("notep".into()), 0, &names, &[]));
    assert!(!corroborates(&Command::Open("chrome".into()), 0, &names, &[]));
    assert_eq!(select("editor", &["Editor".into(), "Editor".into()], &[]), None);
    assert_eq!(select("notep", &names, &[]), Some((0, true)));
    assert_eq!(select("chrome", &names, &[]), Some((1, false)));
    assert_eq!(select("my research tool", &names, &[]), Some((2, false)));
    assert_eq!(select("my reseach tool", &names, &[]), Some((2, true)));
    assert_eq!(select("calculeter", &names, &[]), Some((3, true)));
    assert_eq!(select("paint", &["Pains".into(), "Point".into()], &[]), None);
    assert_eq!(parse("bhai calculator khol dijiye"), Some(Command::Open("calculator".into())));
    assert_eq!(parse("band karo chrome"), Some(Command::Close("chrome".into())));
}
