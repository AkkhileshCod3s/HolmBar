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

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
    auto options = whisper_context_default_params();
    options.use_gpu = false;
    auto *ctx = whisper_init_from_file_with_params(argv[1], options);
    if (!ctx) return 3;
    auto p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.n_threads = std::clamp(std::thread::hardware_concurrency()/2, 1u, 8u);
    p.no_context = p.single_segment = p.no_timestamps = true;
    p.print_progress = p.print_realtime = p.print_timestamps = false;
    p.temperature_inc = 0;
    p.language = "en";
    p.initial_prompt = "English and Hinglish. Windows desktop, applications, khol do, band karo.";
    std::puts("ready");
    std::fflush(stdout);
    uint32_t count;
    while (std::fread(&count, sizeof count, 1, stdin) == 1 && count && count <= 16000*18) {
        std::vector<float> samples(count);
        if (std::fread(samples.data(), sizeof(float), count, stdin) != count) break;
        std::string text;
        float confidence = 0;
        int tokens = 0;
        if (!whisper_full(ctx, p, samples.data(), count)) {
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
    whisper_free(ctx);
}
