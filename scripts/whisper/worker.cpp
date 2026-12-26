// Private stdin/stdout only. No audio files or network service.
#include <whisper.h>
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <fcntl.h>
#include <io.h>
#include <string>
#include <vector>
#include <thread>
#include <cmath>
#include <windows.h>
#include <sherpa-204.h>

// The downloaded CPU runtime is also used for the local keyword detector.
// Resolve only the pinned C ABI. Do not search PATH for DLLs.
struct Parakeet {
    const SherpaOnnxOfflineRecognizer *rec = nullptr;
#define API(symbol) decltype(&SherpaOnnx##symbol) symbol = nullptr
    API(CreateOfflineRecognizer);
    API(CreateOfflineStream);
    API(AcceptWaveformOffline);
    API(DecodeOfflineStream);
    API(GetOfflineStreamResult);
    API(DestroyOfflineRecognizerResult);
    API(DestroyOfflineStream);
    API(DestroyOfflineRecognizer);
    bool start(int threads) {
        wchar_t path[32768];
        DWORD n = GetFullPathNameW(L"../sherpa-onnx-c-api.dll",32768,path,nullptr);
        if (!n || n>=32768) return false;
        auto lib=LoadLibraryExW(path,nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!lib) return false;
#define BIND(symbol) symbol=reinterpret_cast<decltype(symbol)>(GetProcAddress(lib,"SherpaOnnx" #symbol)); if(!symbol)return false
        BIND(CreateOfflineRecognizer); BIND(CreateOfflineStream);
        BIND(AcceptWaveformOffline); BIND(DecodeOfflineStream);
        BIND(GetOfflineStreamResult); BIND(DestroyOfflineRecognizerResult);
        BIND(DestroyOfflineStream); BIND(DestroyOfflineRecognizer);
        SherpaOnnxOfflineRecognizerConfig c{};
        c.feat_config.sample_rate=16000;
        c.feat_config.feature_dim=80;
        auto &m=c.model_config;
        m.transducer.encoder="parakeet/encoder.int8.onnx";
        m.transducer.decoder="parakeet/decoder.int8.onnx";
        m.transducer.joiner="parakeet/joiner.int8.onnx";
        m.tokens="parakeet/tokens.txt";
        m.model_type="nemo_transducer";
        m.provider="cpu";
        m.num_threads=threads;
        c.decoding_method="greedy_search";
        rec=CreateOfflineRecognizer(&c);
        return rec!=nullptr;
    }
    ~Parakeet(){if(rec) DestroyOfflineRecognizer(rec);}
    float decode(const std::vector<float>& samples,std::string& text){
        auto stream=CreateOfflineStream(rec);
        if(!stream) return 0;
        AcceptWaveformOffline(stream,16000,samples.data(),static_cast<int>(samples.size()));
        DecodeOfflineStream(rec,stream);
        auto r=GetOfflineStreamResult(stream);
        float score=0;
        if(r){
            if(r->text) text=r->text;
            // Absent token probabilities require independent corroboration.
            if(!text.empty()) score=0.55f;
            if(r->ys_log_probs && r->count>0){
                score=0;
                for(int i=0;i<r->count;i++)score+=std::exp(r->ys_log_probs[i])/r->count;
            }
            DestroyOfflineRecognizerResult(r);
        }
        DestroyOfflineStream(stream);
        return score;
    }
};

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
    auto options = whisper_context_default_params();
    options.use_gpu = false;
    SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    Parakeet para;
    const bool tdt=std::string(argv[1])=="parakeet";
    auto *ctx=tdt ? nullptr : whisper_init_from_file_with_params(argv[1], options);
    if(!tdt && !ctx) return 3;
    auto opt=whisper_vad_default_context_params();
    opt.use_gpu=false;
    opt.n_threads=1;
    auto *vad=whisper_vad_init_from_file_with_params("silero.bin",opt);
    if(!vad) return 4;
    auto p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.n_threads = std::clamp(std::thread::hardware_concurrency()/2, 1u, 8u);
    if(tdt && !para.start(p.n_threads)) return 5;
    p.no_context = p.single_segment = p.no_timestamps = true;
    p.print_progress = p.print_realtime = p.print_timestamps = false;
    p.temperature_inc = 0;
    p.language = "en";
    p.initial_prompt = "English and Hinglish. Windows desktop, applications, khol do, band karo.";
    std::puts("ready");
    std::fflush(stdout);
    uint32_t count;
    while (std::fread(&count, sizeof count, 1, stdin) == 1 && count) {
        const bool dictation = count >> 31;
        count &= 0x7fffffff;
        if(!count || count>16000*30) break;
        std::vector<float> samples(count);
        if (std::fread(samples.data(), sizeof(float), count, stdin) != count) break;
        std::string text;
        float confidence = 0;
        int tokens = 0;
        p.language=dictation ? "auto" : "en";
        p.initial_prompt=dictation ? "English and Hinglish. Aap kaise hain? Kya aap meri madad kar sakte hain? Thank you." : "English and Hinglish. Windows desktop, applications, khol do, band karo.";
        p.single_segment=!dictation;
        // Short commands need far fewer encoder frames than a 30 second dictation.
        p.audio_ctx=std::clamp<int>((count/320+191)/32*32,dictation ? 448 : 384,1500);
        bool speech=false;
        if(whisper_vad_detect_speech(vad,samples.data(),count)){
            int voiced=0;
            auto probs=whisper_vad_probs(vad);
            for(int i=0;i<whisper_vad_n_probs(vad);i++) if(probs[i]>0.35f) ++voiced;
            speech=voiced>=3;
        }
        if(speech && tdt){
            confidence=para.decode(samples,text);
            tokens=1;
        } else if (speech && !whisper_full(ctx, p, samples.data(), count)) {
            for (int s=0; s<whisper_full_n_segments(ctx); ++s) {
                if (whisper_full_get_segment_no_speech_prob(ctx,s) > 0.75f) continue;
                text += whisper_full_get_segment_text(ctx,s);
                for (int j=0;j<whisper_full_n_tokens(ctx,s);++j) {
                    if (whisper_full_get_token_id(ctx,s,j) >= whisper_token_eot(ctx)) continue;
                    confidence += whisper_full_get_token_p(ctx,s,j);
                    ++tokens;
                }
            }
        }
        for (auto &c : text) if (static_cast<unsigned char>(c)<32) c=' ';
        std::printf("%.3f\t%s\n", confidence/std::max(tokens,1),text.c_str());
        std::fflush(stdout);
    }
    whisper_vad_free(vad);
    if(ctx) whisper_free(ctx);
}
