// Grade one standard cut of 16-bit RGB frames, reading and writing raw RGB48LE.
// Approximate linear light for glow, then roll off the brightest reflections.
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
using namespace std;
constexpr int W = 2560, H = 1440, S = W * H, dW = W / 4, dH = H / 4;
using ui = uint16_t;
struct RGB {
  float r, g, b;
};
static ui detail[3 * S], render[3 * S];
static RGB unit[S];
static float hot[dW * dH], bg[dW * dH], temp[dW * dH], mid[dW * dH];
inline float sat(float x) { return min(1.f, max(0.f, x)); }
inline float sm(float a, float b, float t) {
  t = sat((t - a) / (b - a));
  return t * t * (3 - 2 * t);
}
inline RGB linear(ui *p) {
  float x = p[0] * (1.f / 65535), y = p[1] * (1.f / 65535),
        z = p[2] * (1.f / 65535);
  return {x * x, y * y, z * z};
}
inline float luma(RGB a) { return .245f * a.r + .683f * a.g + .072f * a.b; }
inline float lerp(float a, float b, float v) { return a + (b - a) * v; }
inline RGB mul(RGB a, float v) { return {a.r * v, a.g * v, a.b * v}; }
inline ui enc(float a, float noise) {
  float u = sqrtf(max(0.f, a));
  u = u < .87f ? u : .87f + .13f * (1.f - expf(-7.692f * (u - .87f)));
  return ui(65535.f * sat(u + noise) + .46f);
}
void blur(float *src, float *dest, int R, int Q) {
  for (int y = 0; y < dH; y++) {
    int j = y * dW;
    float sum = src[j] * (R + 1);
    for (int x = 1; x <= R; x++)
      sum += src[j + x];
    for (int x = 0; x < dW; x++) {
      temp[x + j] = sum / (2 * R + 1);
      sum += src[j + min(dW - 1, x + 1 + R)] - src[j + max(x - R, 0)];
    }
  }
  for (int x = 0; x < dW; x++) {
    float sum = temp[x] * (Q + 1);
    for (int y = 1; y <= Q; y++)
      sum += temp[x + y * dW];
    for (int y = 0; y < dH; y++) {
      dest[y * dW + x] = sum / (2 * Q + 1);
      sum +=
          temp[x + min(dH - 1, y + 1 + Q) * dW] - temp[x + max(y - Q, 0) * dW];
    }
  }
}
inline float tap(float *x, int a, int b) {
  float u = max(0.f, a * .25f - .375f), v = max(0.f, b * .25f - .375f);
  int i = min(dW - 2, int(u)), j = min(dH - 2, int(v));
  u = sat(u - i);
  v = sat(v - j);
  float *m = x + j * dW + i;
  return lerp(lerp(m[0], m[1], u), lerp(m[dW], m[dW + 1], u), v);
}
int main() {
  constexpr int start = 0, end = 174;
  for (int i = start; i < end; i++) {
    if (fread(detail, sizeof(detail), 1, stdin) != 1)
      return 2;
    for (int y = 0; y < H; y++) {
      float v = (y + .5f) / H - .5f;
      for (int x = 0; x < W; x++) {
        int j = W * y + x;
        float u = (x + .5f) / W - .5f;
        RGB a = linear(detail + 3 * j);
        float l = luma(a);
        // Preserve detail and cool the low tones a little.
        float contrast = .79f + .244f * sm(0, .162, l);
        if (i >= 166)
          contrast *= sm(170, 166, i);
        a = mul(a, contrast);
        a.b += .00022f * sm(.12f, .004f, l * contrast);
        a.g += .000122f;
        a.r += .000069f;
        float d2 = u * u + v * v;
        float falloff = 1.f - .98f * d2;
        unit[j] = mul(a, falloff);
      }
    }
    // Downsample highlights for two inexpensive, soft bloom radii.
    for (int y = 0; y < dH; y++)
      for (int x = 0; x < dW; x++) {
        float sum = 0;
        for (int b = 0; b < 4; b++)
          for (int a = 0; a < 4; a++)
            sum += max(0.f, luma(unit[W * (4 * y + b) + 4 * x + a]) - .435f);
        hot[y * dW + x] = sum * .0625f;
      }
    blur(hot, mid, 2, 2);
    blur(mid, mid, 2, 2);
    blur(mid, bg, 12, 10);
    blur(bg, bg, 13, 9);
    for (int y = 0; y < H; y++) {
      uint32_t seed = uint32_t(y + 1) * 193211 ^ uint32_t(i + 1) * 8325379;
      for (int x = 0; x < W; x++) {
        int j = y * W + x;
        float g = tap(mid, x, y) * .067f + tap(bg, x, y) * .081f;
        RGB val = unit[j];
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        float dither =
            (int(seed & 255) + int((seed >> 8) & 255) - 255) * (.0022f / 255.f);
        render[3 * j] = enc(val.r + g, dither);
        render[3 * j + 1] = enc(val.g + .922f * g, dither);
        render[3 * j + 2] = enc(val.b + .875f * g, dither);
      }
    }
    if (fwrite(render, sizeof(render), 1, stdout) != 1)
      return 4;
  }
}
