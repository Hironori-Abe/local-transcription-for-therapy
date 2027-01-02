#include "transcribe.h"

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <limits>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#elif defined(__linux__)
#include <sys/prctl.h>
#endif

namespace {
uint16_t u16(const unsigned char *bytes) {
    return uint16_t(bytes[0]) | (uint16_t(bytes[1]) << 8);
}

uint32_t u32(const unsigned char *bytes) {
    return uint32_t(u16(bytes)) | (uint32_t(u16(bytes + 2)) << 16);
}

std::vector<float> read_wav(const std::filesystem::path &path) {
    std::ifstream wav(path, std::ios::binary);
    unsigned char header[12];
    auto tag = [](const unsigned char *bytes) { return std::string_view(reinterpret_cast<const char *>(bytes), 4); };
    if (!wav.read(reinterpret_cast<char *>(header), sizeof header)
        || tag(header) != "RIFF" || tag(header + 8) != "WAVE") {
        throw std::runtime_error("invalid WAV header");
    }
    bool pcm = false;
    unsigned char chunk[8];
    while (wav.read(reinterpret_cast<char *>(chunk), sizeof chunk)) {
        const auto size = u32(chunk + 4);
        const auto next = wav.tellg() + std::streamoff(uint64_t(size) + (size & 1));
        if (tag(chunk) == "fmt " && size >= 16) {
            unsigned char format[16];
            if (!wav.read(reinterpret_cast<char *>(format), sizeof format)) break;
            pcm = u16(format) == 1 && u16(format + 2) == 1
                && u32(format + 4) == 16000 && u16(format + 14) == 16;
        } else if (tag(chunk) == "data" && pcm && !(size & 1)) {
            const auto start = wav.tellg();
            wav.seekg(0, std::ios::end);
            if (size > wav.tellg() - start) break;
            wav.seekg(start);
            std::vector<float> samples(size / 2);
            unsigned char block[8192];
            for (size_t i = 0; i < samples.size();) {
                const auto count = std::min(samples.size() - i, sizeof block / 2);
                if (!wav.read(reinterpret_cast<char *>(block), count * 2)) {
                    throw std::runtime_error("truncated WAV data");
                }
                for (size_t j = 0; j < count; ++j) {
                    const int sample = u16(block + j * 2);
                    samples[i++] = float(sample < 32768 ? sample : sample - 65536) / 32768;
                }
            }
            return samples;
        }
        wav.seekg(next);
    }
    throw std::runtime_error("expected 16 kHz mono PCM16 WAV");
}

void quoted(std::ostream &out, const char *str) {
    out << '"';
    while (str && *str) {
        const auto ch = static_cast<unsigned char>(*str++);
        if (ch == '"' || ch == '\\') out << '\\' << ch;
        else if (ch < 32) {
            constexpr char hex[] = "0123456789abcdef";
            out << "\\u00" << hex[ch >> 4] << hex[ch & 15];
        } else out << ch;
    }
    out << '"';
}

std::string normalized_uuid(const char *value) {
    std::string uuid;
    if (!value) return uuid;
    for (; *value; ++value) {
        if (*value != '-') uuid += *value >= 'A' && *value <= 'F' ? *value + ('a' - 'A') : *value;
    }
    return uuid;
}

transcribe_device_t find_vulkan_device(std::string_view uuid, std::string_view name) {
    transcribe_device_t by_uuid = nullptr;
    transcribe_device_t by_name = nullptr;
    int uuid_matches = 0;
    int name_matches = 0;
    for (int index = 0; index < transcribe_device_count(); ++index) {
        auto device = transcribe_device_get(index);
        transcribe_device_info info;
        transcribe_device_info_init(&info);
        if (transcribe_device_get_info(device, &info) != TRANSCRIBE_OK
            || !info.kind || std::string_view(info.kind) != "vulkan") continue;
        const auto runtime_uuid = normalized_uuid(info.device_uuid);
        if (!uuid.empty() && runtime_uuid == uuid) {
            by_uuid = device;
            ++uuid_matches;
        }
        if ((uuid.empty() || runtime_uuid.empty()) && info.description && info.description == name) {
            by_name = device;
            ++name_matches;
        }
    }
    if (uuid_matches == 1) return by_uuid;
    if (uuid_matches == 0 && name_matches == 1) return by_name;
    return nullptr;
}

int run(const std::vector<std::string> &args) {
    // model, private wav, private JSON, language, backend, UUID, GPU name, threads
    if (args.size() != 8 || (args[4] != "cpu" && args[4] != "vulkan")) return 2;

    transcribe_log_set([](transcribe_log_level, const char *, void *) {}, nullptr);
    transcribe_backend_init_params backend;
    transcribe_backend_init_params_init(&backend);
    const bool gpu = args[4] == "vulkan";
    backend.allowed_backends = TRANSCRIBE_BACKEND_MASK_CPU | (gpu ? TRANSCRIBE_BACKEND_MASK_VULKAN : 0);
    if (transcribe_init_backends_ex(&backend) != TRANSCRIBE_OK) return gpu ? 20 : 2;

    transcribe_model_load_params model_params;
    transcribe_model_load_params_init(&model_params);
    model_params.backend = gpu ? TRANSCRIBE_BACKEND_VULKAN : TRANSCRIBE_BACKEND_CPU;
    if (gpu) {
        model_params.device = find_vulkan_device(args[5], args[6]);
        if (!model_params.device) return 20;
    }
    if (!std::filesystem::u8path(args[0]).is_absolute()) return 2;

    transcribe_model *model_raw = nullptr;
    const auto load_status = transcribe_model_load_file(args[0].c_str(), &model_params, &model_raw);
    if (load_status != TRANSCRIBE_OK) {
        return gpu && (load_status == TRANSCRIBE_ERR_BACKEND || load_status == TRANSCRIBE_ERR_OOM) ? 20 : 2;
    }
    const std::unique_ptr<transcribe_model, decltype(&transcribe_model_free)> model(model_raw, transcribe_model_free);

    transcribe_device_info selected;
    transcribe_device_info_init(&selected);
    if (transcribe_device_get_info(transcribe_model_device(model.get()), &selected) != TRANSCRIBE_OK
        || !selected.kind || args[4] != selected.kind) return gpu ? 20 : 2;

    transcribe_session_params session_params;
    transcribe_session_params_init(&session_params);
    session_params.n_threads = std::stoi(args[7]);
    transcribe_session *session_raw = nullptr;
    const auto session_status = transcribe_session_init(model.get(), &session_params, &session_raw);
    if (session_status != TRANSCRIBE_OK) {
        return gpu && (session_status == TRANSCRIBE_ERR_BACKEND || session_status == TRANSCRIBE_ERR_OOM) ? 20 : 2;
    }
    const std::unique_ptr<transcribe_session, decltype(&transcribe_session_free)> session(session_raw, transcribe_session_free);
    std::cerr << "LOTT_COHERE_READY" << std::endl;
    std::string command;
    if (!std::getline(std::cin, command) || command != "start") return 3;

    const auto samples = read_wav(std::filesystem::u8path(args[1]));
    if (samples.size() > size_t(std::numeric_limits<int>::max())) return 2;
    transcribe_run_params run_params;
    transcribe_run_params_init(&run_params);
    // transcribe.cpp uses a null language hint for automatic recognition.
    run_params.language = args[3] == "auto" ? nullptr : args[3].c_str();
    run_params.timestamps = TRANSCRIBE_TIMESTAMPS_WORD;
    run_params.transcript_style = TRANSCRIBE_TRANSCRIPT_STYLE_VERBATIM;
    if (!samples.empty()) {
        const auto status = transcribe_run(session.get(), samples.data(), int(samples.size()), &run_params);
        if (status != TRANSCRIBE_OK && status != TRANSCRIBE_ERR_INPUT_TOO_SHORT) {
            return gpu && (status == TRANSCRIBE_ERR_BACKEND || status == TRANSCRIBE_ERR_OOM) ? 21 : 2;
        }
    }
    std::ofstream out(std::filesystem::u8path(args[2]), std::ios::binary);
    if (!out) return 2;
    out << "{\"version\":1,\"device\":";
    quoted(out, selected.kind);
    out << ",\"language\":";
    quoted(out, args[3].c_str());
    out << ",\"durationMs\":" << (samples.size() + 15) / 16 << ",\"text\":";
    quoted(out, transcribe_full_text(session.get()));
    out << ",\"words\":[";
    const int count = transcribe_n_words(session.get());
    for (int index = 0; index < count; ++index) {
        transcribe_word word;
        transcribe_word_init(&word);
        if (transcribe_get_word(session.get(), index, &word) != TRANSCRIBE_OK) return 2;
        if (index) out << ',';
        out << "{\"text\":";
        quoted(out, word.text);
        out << ",\"startMs\":" << word.t0_ms << ",\"endMs\":" << word.t1_ms << '}';
    }
    out << "]}";
    out.close();
    return out ? 0 : 2;
}

int run_checked(const std::vector<std::string> &args) {
    try {
        return run(args);
    } catch (const std::exception &) {
        // Paths and decoded speech must stay out of logs.
        std::cerr << "lott-cohere: could not process the request\n";
        return 2;
    }
}
} // namespace

#ifdef _WIN32
int wmain(int argc, wchar_t **argv) {
    std::vector<std::string> args;
    for (int i = 1; i < argc; ++i) {
        const int size = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, argv[i], -1, nullptr, 0, nullptr, nullptr);
        if (size <= 0) return 2;
        std::string value(size, '\0');
        if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, argv[i], -1, value.data(), size, nullptr, nullptr)) return 2;
        value.pop_back();
        args.push_back(std::move(value));
    }
    return run_checked(args);
}
#else
int main(int argc, char **argv) {
#ifdef __linux__
    if (prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) != 0) return 2;
#endif
    return run_checked(std::vector<std::string>(argv + 1, argv + argc));
}
#endif
