// Single-window research comparison. Build and run as described in m2-period-study.md.
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <iomanip>
#include <iostream>
#include <numeric>
#include <string_view>
#include <vector>

constexpr int sample_rate = 48000;
constexpr int frames = 4096;
constexpr int max_lag = 1200;
constexpr double pi = 3.14159265358979323846;
using Frame = std::array<double, frames>;
using Curve = std::array<double, max_lag + 2>;

struct Extremum {
    double lag = 0;
    double value = 0;
};

Extremum interpolate(const Curve& curve, int i) {
    const double left = curve[i - 1], mid = curve[i], right = curve[i + 1];
    const double curvature = left - 2 * mid + right;
    const double offset = curvature == 0 ? 0 : std::clamp((left - right) / (2 * curvature), -0.5, 0.5);
    return {i + offset, mid + 0.25 * (right - left) * offset};
}

struct Estimate {
    double hz = 0;
    double strength = 0;
};

Estimate yin(const Curve& difference, const Curve& normalized) {
    for (int i = 2; i <= max_lag; ++i) {
        if (normalized[i] > normalized[i - 1] || normalized[i] >= normalized[i + 1]) continue;
        const double depth = interpolate(normalized, i).value;
        if (depth >= 0.10) continue;
        int raw_min = i;
        if (i > 2 && difference[i - 1] < difference[raw_min]) raw_min = i - 1;
        if (i < max_lag && difference[i + 1] < difference[raw_min]) raw_min = i + 1;
        return {sample_rate / interpolate(difference, raw_min).lag, std::clamp(1 - depth, 0.0, 1.0)};
    }
    return {};
}

Estimate mcleod(const Curve& nsdf) {
    std::vector<Extremum> peaks;
    int i = 1;
    while (i <= max_lag && nsdf[i] > 0) ++i; // Exclude the zero-lag lobe.
    while (i <= max_lag) {
        if (nsdf[i] <= 0) {
            ++i;
            continue;
        }
        int best = i;
        while (i <= max_lag && nsdf[i] > 0) {
            if (nsdf[i] > nsdf[best]) best = i;
            ++i;
        }
        if (best >= 2 && nsdf[best] >= nsdf[best + 1])
            peaks.push_back(interpolate(nsdf, best));
    }
    double highest = 0;
    for (const auto& peak : peaks) highest = std::max(highest, peak.value);
    for (const auto& peak : peaks) {
        if (peak.value >= std::max(0.80, 0.93 * highest))
            return {sample_rate / peak.lag, std::min(1.0, peak.value)};
    }
    return {};
}

std::array<Estimate, 2> measure(Frame input) {
    const double mean = std::accumulate(input.begin(), input.end(), 0.0) / frames;
    std::array<double, frames + 1> energy{};
    for (int i = 0; i < frames; ++i) {
        input[i] -= mean;
        energy[i + 1] = energy[i] + input[i] * input[i];
    }
    if (energy.back() <= 1e-16) return {};
    constexpr int anchor = frames / 2;
    Curve difference{}, normalized{}, nsdf{};
    normalized[0] = nsdf[0] = 1;
    double cumulative = 0;
    for (int lag = 1; lag <= max_lag + 1; ++lag) {
        double squared_difference = 0;
        for (int i = 0; i < anchor; ++i) {
            const double delta = input[i] - input[i + lag];
            squared_difference += delta * delta;
        }
        difference[lag] = squared_difference;
        cumulative += squared_difference;
        normalized[lag] = cumulative > 0 ? lag * squared_difference / cumulative : 1;
        const double correlation = std::inner_product(input.begin(), input.end() - lag, input.begin() + lag, 0.0);
        const double denominator = energy[frames - lag] + (energy[frames] - energy[lag]);
        nsdf[lag] = denominator > 0 ? 2 * correlation / denominator : 0;
    }
    return {yin(difference, normalized), mcleod(nsdf)};
}

using Name = std::string_view;

Frame tone(Name wave, double hz, double phase) {
    Frame frame{};
    auto add = [&](int harmonic, double amplitude, double shift = 0) {
        if (harmonic * hz >= 0.45 * sample_rate) return;
        for (int i = 0; i < frames; ++i) {
            const double angle = 2 * pi * hz * i / sample_rate + phase;
            frame[i] += amplitude * std::sin(harmonic * angle + shift);
        }
    };
    if (wave == "weak_first") {
        add(1, 0.1);
        add(2, 1);
    } else if (wave == "missing_first") {
        add(2, 1);
        add(3, 0.7);
    } else if (wave == "even_only") {
        add(2, 1);
        add(4, 0.35);
    } else if (wave == "sine" || wave == "high_sine") {
        add(1, 1);
    } else {
        for (int k = 1; k <= 32; ++k) {
            if (wave == "saw") add(k, 1.0 / k);
            if (wave == "square" && k % 2) add(k, 1.0 / k);
            if (wave == "triangle" && k % 2) add(k, (k % 4 == 1 ? 1.0 : -1.0) / (k * k));
            if (wave == "pulse") add(k, std::sin(pi * k / 8) / k, pi / 2);
        }
    }
    double peak = 0;
    for (double s : frame) peak = std::max(peak, std::abs(s));
    for (double& s : frame) s *= 0.6 / peak;
    return frame;
}

double line_magnitude(const Frame& frame, double hz) {
    double real = 0;
    double imaginary = 0;
    for (int i = 0; i < frames; ++i) {
        const double hann = 0.5 * (1 - std::cos(2 * pi * i / (frames - 1)));
        const double angle = 2 * pi * hz * i / sample_rate;
        real += hann * frame[i] * std::cos(angle);
        imaginary += hann * frame[i] * std::sin(angle);
    }
    return std::hypot(real, imaginary);
}

void row(Name wave, int key, int cents, double phase, double truth, const Frame& input,
         const Frame* next = nullptr) {
    const auto estimates = measure(input);
    std::cout << wave << ',' << key << ',' << cents << ',' << phase << ',' << truth;
    for (const auto& e : estimates) std::cout << ',' << e.hz << ',' << e.strength;
    std::cout << ',';
    if (next && estimates[1].hz > 0) {
        const double candidate = estimates[1].hz;
        const double upper = line_magnitude(*next, candidate);
        if (upper > 0) std::cout << line_magnitude(*next, candidate / 2) / upper;
    }
    std::cout << '\n';
}

void pitched(Name wave, int key) {
    for (int cents : {-13, 17}) {
        const double hz = 440 * std::exp2((key - 69 + cents / 100.0) / 12);
        for (double phase : {0.17, 1.13}) {
            const auto input = tone(wave, hz, phase);
            const double truth = wave == "even_only" ? 2 * hz : hz;
            if (wave == "weak_first" || wave == "even_only") {
                const auto next = tone(wave, hz, phase + 2 * pi * frames * hz / sample_rate);
                row(wave, key, cents, phase, truth, input, &next);
            } else {
                row(wave, key, cents, phase, truth, input);
            }
        }
    }
}

int main() {
    std::cout << std::setprecision(12)
              << "wave,source_midi,detune_cents,phase_rad,truth_hz,yin_hz,yin_strength,"
                 "mpm_hz,mpm_strength,next_half_to_mpm_amplitude\n";
    for (Name wave : {"sine", "triangle", "saw", "square", "pulse", "weak_first", "missing_first", "even_only"})
        for (int key : {36, 48, 60, 69, 72, 84, 96}) pitched(wave, key);
    for (int key : {108, 120, 127}) pitched("high_sine", key);
    Frame control{};
    row("silence", -1, 0, 0, 0, control);
    control.fill(0.25);
    row("dc", -1, 0, 0, 0, control);
    std::uint32_t random = 76543;
    for (int trial = 0; trial < 16; ++trial) {
        for (double& s : control) {
            random = 1664525u * random + 1013904223u;
            s = static_cast<double>(random) / 4294967296.0 - 0.5;
        }
        row("noise", -1, 0, 0, 0, control);
    }
}
