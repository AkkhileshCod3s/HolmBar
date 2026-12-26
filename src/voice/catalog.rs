//! Fixed upstream release files. Nothing is executed or extracted before verification.
pub struct Asset {
    pub path: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha: &'static str,
}
pub const COMMON: usize = 7;
pub static FILES: [Asset; 12] = [
    Asset {
        path: "runtime.tar.bz2",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/sherpa-onnx-v2.0.4-win-x64-shared-MT-Release-lib.tar.bz2",
        bytes: 8720908,
        sha: "895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050",
    },
    Asset {
        path: "wake.tar.bz2",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01.tar.bz2",
        bytes: 17626723,
        sha: "f170013b4716e41b62b9bfd809687c207cef798ef9bc6534d524e17af9b6561a",
    },
    Asset {
        path: "asr/decoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26/resolve/672fbf1b30579d6585301139bb363f42a0ad4a24/decoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
        bytes: 1307236,
        sha: "98da299f471e38bb4e1a8df579b8cc9122d6039576a77e357b3c60f17dd83b02",
    },
    Asset {
        path: "asr/encoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26/resolve/672fbf1b30579d6585301139bb363f42a0ad4a24/encoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
        bytes: 71083163,
        sha: "563fde436d16cf7607cf408cd6b30909819d03162652ef389c2450ced3f45ac1",
    },
    Asset {
        path: "asr/joiner-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26/resolve/672fbf1b30579d6585301139bb363f42a0ad4a24/joiner-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
        bytes: 259335,
        sha: "d944208d660d67c8d72cd2acaeac971fa5ceb8c80e76c1968148846fedd6e297",
    },
    Asset {
        path: "asr/tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26/resolve/672fbf1b30579d6585301139bb363f42a0ad4a24/tokens.txt",
        bytes: 5048,
        sha: "49e3c2646595fd907228b3c6787069658f67b17377c60aeb8619c4551b2316fb",
    },
    Asset {
        path: "whisper/silero.bin",
        url: "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin",
        bytes: 885098,
        sha: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
    },
    Asset {
        path: "whisper/ggml-small-q5_1.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
        bytes: 190085487,
        sha: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    },
    Asset {
        path: "whisper/ggml-medium-q5_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-medium-q5_0.bin",
        bytes: 539212467,
        sha: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
    },
    Asset {
        path: "whisper/ggml-large-v3-turbo-q5_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
        bytes: 574041195,
        sha: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
    Asset {
        path: "whisper/ggml-large-v3-q5_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-q5_0.bin",
        bytes: 1081140203,
        sha: "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
    },
    Asset {
        path: "parakeet.tar.bz2",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
        bytes: 488140948,
        sha: "45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d",
    },
];
pub const NAMES: [&str; 5] = ["Whisper Small", "Whisper Medium", "Whisper Turbo", "Whisper Large v3", "Parakeet V3"];
pub const RAM: [&str; 5] = ["4 GB", "6 GB", "6 GB", "8 GB", "4 GB"];
pub const IDS: [&str; 5] = ["small", "medium", "turbo", "large", "parakeet"];
pub const MODELS: [&str; 5] = [super::whisper::SMALL, super::whisper::MEDIUM, super::whisper::TURBO, super::whisper::LARGE, super::whisper::PARA];
pub fn index(id: &str) -> Option<usize> {
    IDS.iter().position(|v| *v == id)
}
