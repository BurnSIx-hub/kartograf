//! Мелкий рельеф ([`crate::dents`]) на видеокарте. Земля к этому времени уже нарисована —
//! любыми слоями, картинками и дорогами. Она копируется с экрана, а дальше два прохода:
//! первый превращает гладкое поле кисти в высоту с рваным краем и находит, где земля голая;
//! второй кладёт свет, тень, сырость, голую землю и камешки поверх скопированного.
//!
//! Весь рисунок привязан к карте, а не к экрану: одна и та же яма одинакова при любом сдвиге,
//! и плитки выгрузки сходятся без шва.

use crate::dents::{Dents, Ground, Kind, Layer, Look, PER};
use crate::map::{Segment, segment_distance};
use crate::mask::{CHUNK, Mask};
use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// На сколько клеток рельеф сказывается вокруг себя: самая длинная тень и изгиб края.
pub fn reach(d: &Dents) -> f32 {
    if d.tall() { 2.9 } else { 1.5 }
}
/// До какой высоты и глубины доходит земля, клетки: высота кадра хранится целым числом, и что
/// выше запаса, срезалось бы полкой. Неровность и волны ложатся поверх самых глубоких ям.
fn range(d: &Dents) -> f32 {
    let waves = if d.look.wave > 0.0 || !d.rough.is_empty() { 1.8 } else { 0.0 };
    waves + if d.tall() { 3.0 } else { 1.4 }
}
/// На сколько клеток вокруг мазка земля берёт его вид: дальше рваный край не заходит.
const HALO: f32 = 0.45;
/// Яма — то, что ниже нетронутой земли у своего края, даже если это макушка холма. Край ищется в
/// стольких клетках: выкопанное шире двух таких расстояний — уже просто местность.
pub const AROUND: f32 = 3.5;
/// Точек маски на точку земли у края, не меньше: она плавная, хватает и грубого.
const BRINK: usize = 4;
/// Клеток в куске поля.
pub const CHUNK_CELLS: f32 = (CHUNK / PER) as f32;
/// Наибольшая сторона текстуры поля; издалека поле берётся реже.
const FIELD_MAX: usize = 2048;
/// Размеры рабочих текстур — кратно этому: уровни размытия ложатся на карту одинаково.
const ALIGN: i32 = 64;

/// Первая строка шейдеров: в браузере — GLSL ES.
pub const VERSION: &str = if cfg!(target_arch = "wasm32") { "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\nprecision highp sampler2DArray;\nprecision highp usampler2D;\n" } else { "#version 330 core\n" };

const VERTEX: &str = "void main() { vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }\n";

/// Общее обоих проходов. `g` — точка окна, как у видеокарты: начало внизу слева.
/// Числа по видам земли — трава, земля, камень, снег, песок.
const COMMON: &str = r#"
uniform vec2 u_base;
uniform float u_ppc, u_blur;
uniform vec2 u_copy;
uniform vec4 u_have;
uniform sampler2D u_top, u_land, u_kind, u_field, u_whose, u_looks;
uniform vec4 u_land_at;
uniform vec2 u_field_at;
uniform float u_field_per;
uniform bool u_styled;
// Слои поверх основы: по два на лист — сила и высота одного, сила и высота другого.
uniform sampler2DArray u_over;
uniform int u_layers;
// Предел высоты в текстуре, клетки.
uniform float u_range;
// Высота нетронутой земли у края ближайшей ямы: на холме — его макушка.
uniform sampler2D u_brink;
const vec3 LUMA = vec3(0.3, 0.59, 0.11);
vec2 cell(vec2 g) { return vec2(u_base.x + g.x / u_ppc, u_base.y - g.y / u_ppc); }
float hash(ivec2 p, int s) {
    uint v = uint(p.x) * 0x9E3779B1u ^ uint(p.y) * 0x85EBCA77u ^ uint(s) * 0xC2B2AE3Du;
    v ^= v >> 15; v *= 0x2C1B3C6Du; v ^= v >> 12; v *= 0x297A2D39u; v ^= v >> 15;
    return float(v & 0xFFFFu) / 65535.0;
}
float noise(vec2 p, int s) {
    vec2 i = floor(p), f = p - i;
    f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    ivec2 k = ivec2(i);
    return mix(mix(hash(k, s), hash(k + ivec2(1, 0), s), f.x), mix(hash(k + ivec2(0, 1), s), hash(k + ivec2(1, 1), s), f.x), f.y) * 2.0 - 1.0;
}
float fbm(vec2 p, int s) {
    float r = 0.0, a = 0.55;
    for (int k = 0; k < 4; k++) { r += a * noise(p, s + k); p = mat2(1.6, 1.2, -1.2, 1.6) * p + 7.3; a *= 0.5; }
    return r;
}
// Зазубрины края; крупные очертания заложены в самом мазке.
vec2 jag(vec2 p) { return vec2(fbm(p / 0.55, 11), fbm(p / 0.55, 23)) * 0.17 + vec2(fbm(p / 0.2, 31), fbm(p / 0.2, 43)) * 0.05; }
vec4 land_at(sampler2D t, vec2 p) { return texture(t, (p - u_land_at.xy) * u_land_at.zw); }
// Насколько точка ниже этой земли: `h` — высота, `dug` — сколько выкопано.
float fall(vec2 p, float h, float dug) {
    float low = land_at(u_brink, p).r - h;
    // Края ямы на холме покатые, и по ним она мельче, чем копали: добавить, но не ровному месту.
    return dug > 0.0 ? max(-h, min(dug, low + clamp(low - 0.12, 0.0, 0.3))) : -h;
}
float five(float w0, vec4 w, float a, float b, float c, float d, float e) { return a * w0 + b * w.r + c * w.g + d * w.b + e * w.a; }
vec3 five3(float w0, vec4 w, vec3 a, vec3 b, vec3 c, vec3 d, vec3 e) { return a * w0 + b * w.r + c * w.g + d * w.b + e * w.a; }
vec4 field(vec2 p) { return textureLod(u_field, (p * u_field_per - u_field_at) / vec2(textureSize(u_field, 0)), 0.0); }
// Виды — столбцами: склоны, рваный край, голая земля, камешки; ниже — валик, тени, номер земли.
vec4 look(int k, int row) { return texelFetch(u_looks, ivec2(k, row), 0); }
// Чей вид у точки поля: 0 — этажа, дальше — свои у мазков.
int whose(ivec2 t) { return int(texelFetch(u_whose, clamp(t, ivec2(0), textureSize(u_whose, 0) - 1), 0).r * 255.0 + 0.5); }
int whose(vec2 p) { return whose(ivec2(floor(p * u_field_per - u_field_at))); }
// Какие слои есть у точки карты и рядом с ней: по биту на слой.
int laid(vec2 p) {
    if (u_layers == 0) return 0;
    ivec2 t = ivec2(floor(p * u_field_per - u_field_at));
    return int(texelFetch(u_whose, clamp(t, ivec2(0), textureSize(u_whose, 0) - 1), 0).g * 255.0 + 0.5);
}
vec2 over(vec2 p, int k) {
    vec4 v = textureLod(u_over, vec3((p * u_field_per - u_field_at) / vec2(textureSize(u_field, 0)), float(k / 2)), 0.0);
    return k % 2 == 0 ? v.rg : v.ba;
}
// Доли четырёх соседних точек поля по одной оси.
vec4 shares(float f) { float g = 1.0 - f; return vec4(g * g * g, 4.0 - 6.0 * f * f + 3.0 * f * f * f, 4.0 - 6.0 * g * g + 3.0 * g * g * g, f * f * f) / 6.0; }
// Вид у точки карты. Между двумя видами переход плавный: иначе на стыке ям встал бы обрыв.
void style(vec2 p, out vec4 a, out vec4 b) {
    a = look(0, 0); b = look(0, 1);
    if (!u_styled) return;
    vec2 t = p * u_field_per - u_field_at - 0.5;
    ivec2 at = ivec2(floor(t));
    vec4 x = shares(fract(t.x)), y = shares(fract(t.y));
    int one = whose(at);
    vec4 a1 = look(one, 0), b1 = look(one, 1);
    a = vec4(0.0); b = vec4(0.0);
    for (int j = 0; j < 4; j++) for (int i = 0; i < 4; i++) {
        int k = whose(at + ivec2(i, j) - 1);
        float w = x[i] * y[j];
        a += w * (k == one ? a1 : look(k, 0));
        b += w * (k == one ? b1 : look(k, 1));
    }
}
// Светлота окрестности точки: у края копии экрана — ближайшей, где копия ещё есть вся.
float around(vec2 g) {
    float pad = exp2(ceil(max(u_blur, 0.0)));
    vec2 s = clamp(g, min(u_have.xy + pad, u_have.zw), max(u_have.zw - pad, u_have.xy));
    return dot(textureLod(u_top, (s + u_copy) / vec2(textureSize(u_top, 0)), u_blur).rgb, LUMA);
}
// Насколько точка земли светлее своей окрестности: камень, пучок травы, щель.
float bump(vec2 g) {
    vec2 q = clamp(g, u_have.xy + 0.5, u_have.zw - 0.5);
    if (u_blur <= 0.0 || distance(q, g) > 0.01) return 0.0;
    return dot(texelFetch(u_top, ivec2(floor(q) + u_copy), 0).rgb, LUMA) - around(g);
}
// Весь ли пол вокруг закрашен: у края этажа над пустотой в окрестность попадает сама пустота,
// а она на двух снимках выгрузки разная — и по разнице меряется прозрачность.
float whole(vec2 p) {
    float v = land_at(u_land, p).b;
    for (int k = 0; k < 8; k++) { float a = float(k) * 0.7854; v = min(v, land_at(u_land, p + vec2(cos(a), sin(a)) * 0.3).b); }
    return smoothstep(0.9, 1.0, v);
}
"#;

const HEIGHT: &str = r#"
uniform vec2 u_shift;
uniform float u_wave;
out uvec4 o;
uint code(float h) { return uint(clamp((h + u_range) / (2.0 * u_range), 0.0, 1.0) * 65535.0); }
// Высота, глубина под землёй вокруг, голая земля и камешек.
uvec4 pack(float h, float low, float m, float stone) { return uvec4(code(h), code(low), uvec2(vec2(m, stone) * 255.0 + 0.5)); }
// Неровная земля: пологие волны без вмятинок и сами вмятинки.
vec2 swell(vec2 p) {
    float dents = smoothstep(0.12, 0.62, fbm(p / 0.62, 101)) * 0.16 + smoothstep(0.2, 0.6, fbm(p / 0.26, 131)) * 0.05;
    return vec2(fbm(p / 2.4, 151) * 0.34 - dents, dents);
}
// Кубическое сглаживание: на свету не видно сетки поля.
struct Cube { vec2 g0, g1, a, b; };
Cube cube(vec2 p) {
    vec2 sz = vec2(textureSize(u_field, 0)), t = p * u_field_per - u_field_at - 0.5, i = floor(t), f = t - i;
    vec2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0, w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0, w3 = f * f * f / 6.0, w2 = 1.0 - w0 - w1 - w3;
    vec2 g0 = w0 + w1, g1 = w2 + w3;
    return Cube(g0, g1, (i - 0.5 + w1 / g0) / sz, (i + 1.5 + w3 / g1) / sz);
}
vec4 soft(Cube c) {
    return c.g0.y * (c.g0.x * texture(u_field, c.a) + c.g1.x * texture(u_field, vec2(c.b.x, c.a.y))) + c.g1.y * (c.g0.x * texture(u_field, vec2(c.a.x, c.b.y)) + c.g1.x * texture(u_field, c.b));
}
vec2 soft(Cube c, int k) {
    float n = float(k / 2);
    vec4 v = c.g0.y * (c.g0.x * textureLod(u_over, vec3(c.a, n), 0.0) + c.g1.x * textureLod(u_over, vec3(c.b.x, c.a.y, n), 0.0)) + c.g1.y * (c.g0.x * textureLod(u_over, vec3(c.a.x, c.b.y, n), 0.0) + c.g1.x * textureLod(u_over, vec3(c.b, n), 0.0));
    return k % 2 == 0 ? v.rg : v.ba;
}
void main() {
    vec2 g = gl_FragCoord.xy + u_shift, p = cell(g);
    vec4 land = land_at(u_land, p), w = land_at(u_kind, p);
    float w0 = max(0.0, 1.0 - dot(w, vec4(1.0)));
    // Половина ползунка — едва заметно, до отказа — видно и на тёмном лугу из пака.
    float wave = u_wave * mix(0.25, 1.1, u_wave) * land.g;
    // Где мазков нет и рядом, считать нечего, кроме общей неровности: на карте с парой ям это
    // почти вся земля.
    float near = 0.0;
    for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) {
        vec4 v = field(p + vec2(i, j) * 0.3);
        near = max(near, max(v.r, max(v.b, v.a)));
    }
    int here = laid(p);
    if (near <= 0.0 && here == 0) {
        float h = wave > 0.0 ? wave * swell(p).x : 0.0;
        o = pack(h, -h, 0.0, 0.0);
        return;
    }
    vec4 a, b;
    style(p, a, b);
    vec2 bent = p + jag(p) * a.g;
    Cube c = cube(bent);
    vec4 f = soft(c);
    if (u_styled) style(bent, a, b);
    float slope = a.r, rag = a.g, bare = a.b, stones = a.a, lip = b.r;
    f.rba *= land.r;
    float tuft = clamp(bump(g) * 5.0, -1.0, 1.0) * whole(p) * five(w0, w, 1.0, 0.7, 2.6, 0.2, 0.2);
    // Один склон круче другого: ровная кромка по кругу давала «лунный кратер».
    float side = noise(p / 1.1, 71) * 0.5 + 0.5;
    float k = mix(0.05, 0.5, slope) * mix(0.62, 1.3, smoothstep(0.15, 0.85, side));
    float lo = max(0.5 - k, 0.015), hi = min(0.5 + k, 0.99);
    float frayed = rag * fbm(p / 0.5, 57) * 0.16, swelling = 1.0 + 0.22 * fbm(p / 0.8, 83) * rag, heap = 0.6 + 0.6 * noise(p / 0.6, 91);
    // Земля — сумма слоёв, и у каждого свой край: ступень внутри ямы такая же рваная и крутая,
    // как её кромка. `sunk` — насколько земля ушла, `steep` — крутизна стен, `rest` — поправка
    // под камешками, `most` — самая большая сила, `dug` — сколько выкопано, на холме или нет.
    float h = 0.0, sunk = 0.0, steep = 0.0, rest = 0.0, most = f.r, dug = 0.0;
    vec2 e = vec2(0.09, 0.0);
    for (int n = -1; n < u_layers; n++) {
        if (n >= 0 && (here >> n & 1) == 0) continue;
        vec2 l = n < 0 ? f.rg : soft(c, n) * vec2(land.r, 1.0);
        if (n >= 0 && l.r <= 0.0) continue;
        most = max(most, l.r);
        float edge = 4.0 * l.r * (1.0 - l.r);
        float calm = l.r + edge * frayed, t = calm + edge * rag * tuft * 0.05;
        // Кочка — купол, не плита. У верхних слоёв край круче: иначе бугры сливаются в один.
        float lo2 = lo, hi2 = hi;
        if (n >= 0 && l.g > 0.0) { lo2 = mix(lo, 0.5, 0.35); hi2 = mix(hi, 0.5, 0.35); }
        float s = smoothstep(lo2, hi2, t);
        if (l.g > 0.0) s = mix(s, smoothstep(0.02, 1.15, t) * 1.12, (0.35 + 0.65 * slope) * (n < 0 ? 1.0 : 0.5));
        sunk += l.g * s;
        rest += l.g * (smoothstep(lo, hi, calm) - s);
        if (l.g > 0.0) continue;
        dug -= l.g * s;
        h += lip * abs(l.g) * 0.35 * smoothstep(0.06, 0.3, t) * (1.0 - smoothstep(0.3, 0.52, t)) * heap;
        // Крутизна — по самому полю: разность соседних точек рвала кромку земли квадратиками.
        // Голая полоса заходит за подножие склона, на ровное дно: на перегибе кромка блестела
        // ниткой.
        vec2 up = n < 0 ? vec2(field(p + e.xy).r - field(p - e.xy).r, field(p + e.yx).r - field(p - e.yx).r) / 0.18
                        : vec2(over(p + e.xy, n).r - over(p - e.xy, n).r, over(p + e.yx, n).r - over(p - e.yx, n).r) / 0.18;
        float x = clamp((t - lo) / (hi + 0.2 - lo), 0.0, 1.0);
        steep += 1.4 * abs(l.g) * 6.0 * x * (1.0 - x) / (hi - lo) * length(up);
    }
    // Дальше предела (`LIMIT` в dents.rs) слои не копают, даже когда ложатся внахлёст.
    float past = sunk - clamp(sunk, -2.0, 2.24);
    sunk -= past;
    dug += min(past, 0.0);
    if (past != 0.0) rest = 0.0;
    h += sunk * swelling;
    // Общая неровность: пологие волны и редкие вмятинки.
    float amount = f.b * 2.7 + wave;
    vec2 rough = swell(p);
    h += amount * rough.x;
    // Дно ямы на холме выше ровной земли, но ниже своих краёв.
    float down = fall(p, sunk, dug);
    float deep = max(0.0, down) + max(0.0, f.b * 1.2 * rough.y - 0.03);
    // Голая земля — где глубоко и круто; клочьями.
    float want = mix(0.62, 0.03, pow(bare, 0.7));
    float m = smoothstep(want - 0.05, want + 0.07, deep * (0.75 + 0.5 * noise(p / 0.7, 171)) + fbm(p / 0.34, 181) * 0.06 + tuft * 0.035 + 0.10 * smoothstep(0.35, 1.1, steep));
    // След колеса вытоптан и без глубины.
    m = max(m, smoothstep(0.45, 0.62, f.a * (0.55 + 0.6 * bare) + fbm(p / 0.45, 191) * 0.22 + tuft * 0.06));
    // Нетронутую землю не пачкает и «голая земля» до отказа.
    m *= smoothstep(0.0, 0.05, bare) * smoothstep(0.0, 0.1, max(most, max(f.b, f.a)));
    float stone = 0.0;
    if ((u_styled || stones > 0.0) && most > 0.2) for (int q = 0; q < 2; q++) { // камешки двух размеров, только в ямах
        float z = q == 0 ? 0.3 : 0.16;
        ivec2 b = ivec2(floor(p / z));
        for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) {
            ivec2 n = b + ivec2(i, j);
            vec2 at = (vec2(n) + 0.2 + 0.6 * vec2(hash(n, 201 + q), hash(n, 211 + q))) * z;
            // Камень целиком того вида, на чьей земле лежит.
            if (hash(n, 221 + q) > (u_styled ? look(whose(at), 0).a : stones) * 0.55) continue;
            vec2 v = field(at).rg;
            float cut = 0.0;
            if (here != 0) {
                // Насыпали поверх ямы — камням лежать не на чем.
                v.g *= smoothstep(0.0, 1.0, v.r);
                cut = max(0.0, -v.g);
                for (int l = 0; l < u_layers; l++) if ((here >> l & 1) == 1) {
                    vec2 u = over(at, l);
                    u.g *= smoothstep(0.0, 1.0, u.r);
                    v = vec2(max(v.r, u.r), v.g + u.g);
                    cut += max(0.0, -u.g);
                }
                v.g = -fall(at, v.g, cut);
            }
            if (v.r * land.r < 0.42 || -v.g < 0.1) continue;
            vec2 d = p - at;
            float a = hash(n, 231 + q) * 6.28, r = z * (0.16 + 0.2 * hash(n, 241 + q));
            d = mat2(cos(a), -sin(a), sin(a), cos(a)) * d;
            d.y *= 1.35;
            float e = length(d) / (r * (1.0 + 0.22 * noise(d / r * 1.6 + vec2(n), 251)));
            if (e < 1.0) { h += sqrt(1.0 - e * e) * r * 0.8; stone = 0.35 + 0.6 * hash(n, 261 + q); }
        }
    }
    // Камень лежит на склоне, а не на травинках: рисунок травы рябил бы на нём.
    if (stone > 0.0) h += rest;
    o = pack(h, down + sunk - h, m, stone);
}
"#;

const LIGHT: &str = r#"
uniform highp usampler2D u_h;
uniform sampler2D u_soil, u_frost;
uniform vec2 u_soil_per, u_frost_per, u_shift, u_sun;
uniform ivec2 u_h_size;
uniform bool u_own;
// Которую землю кладёт этот проход; −1 — она одна на всё.
uniform int u_slot;
// Шагов к солнцу: чем выше бывает земля, тем длиннее тень.
uniform int u_steps;
out vec4 o;
float cells(uint v) { return float(v) / 65535.0 * (2.0 * u_range) - u_range; }
float H(vec2 q) { return cells(texelFetch(u_h, clamp(ivec2(floor(q - u_shift)), ivec2(0), u_h_size - 1), 0).r); }
void main() {
    vec2 q = gl_FragCoord.xy, p = cell(q);
    vec4 land = land_at(u_land, p), w = land_at(u_kind, p);
    // Где пол просвечивает (мягкий край этажа над пустотой), рельеф сходит на нет: прозрачность
    // выгрузки меряется двумя снимками, и всякая правка полупустой точки испортила бы её.
    float cover = smoothstep(0.0, 0.5, land.r) * smoothstep(0.96, 1.0, land.b);
    if (cover <= 0.0) discard;
    // Земля в ямах разная — на каждую свой проход. Чья она, решает та же точка, где взята
    // глубина; посреди ямы стык двух земель ещё и петляет, а не идёт по линейке.
    float part = 1.0;
    if (u_slot >= 0) {
        vec4 a, b;
        style(p, a, b);
        vec2 bent = p + jag(p) * a.g;
        float full = field(bent).r;
        for (int n = 0, here = laid(p); n < u_layers; n++) if ((here >> n & 1) == 1) full = max(full, over(bent, n).r);
        bent += vec2(noise(p / 0.7, 61), noise(p / 0.7, 67)) * 0.42 * smoothstep(0.35, 0.95, full);
        vec2 t = bent * u_field_per - u_field_at - 0.5;
        ivec2 at = ivec2(floor(t));
        vec4 x = shares(fract(t.x)), y = shares(fract(t.y));
        float mine = 0.0, before = 0.0;
        for (int j = 0; j < 4; j++) for (int i = 0; i < 4; i++) {
            int slot = int(look(whose(at + ivec2(i, j) - 1), 1).b + 0.5);
            if (slot == u_slot) mine += x[i] * y[j]; else if (slot < u_slot) before += x[i] * y[j];
        }
        if (mine <= 0.0) discard;
        part = mine / (mine + before);
    }
    float shade = look(0, 1).g;
    if (u_styled) {
        shade = 0.0;
        for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) shade += look(whose(p + vec2(i, j) * 0.14), 1).g / 9.0;
    }
    float w0 = max(0.0, 1.0 - dot(w, vec4(1.0)));
    uvec4 d = texelFetch(u_h, ivec2(floor(q - u_shift)), 0);
    float h = cells(d.r), deep = cells(d.g), m = float(d.b) / 255.0, st = float(d.a) / 255.0;
    vec3 raw = texelFetch(u_top, ivec2(floor(q) + u_copy), 0).rgb, top = raw;
    // Голая земля: под травой и камнем — грунт, под снегом — мёрзлая трава, земля и песок сами темнее.
    vec3 soil = texture(u_soil, p * u_soil_per).rgb, frost = texture(u_frost, p * u_frost_per).rgb;
    float grain = dot(soil, LUMA) - dot(textureLod(u_soil, p * u_soil_per, 4.0).rgb, LUMA);
    vec3 low = u_own ? soil : soil * (w0 + w.g) + frost * w.b + raw * vec3(0.72, 0.68, 0.64) * w.r + raw * vec3(0.70, 0.62, 0.55) * w.a;
    // Уклон по двум шагам: мелкие зазубрины не рябят.
    vec2 g = vec2(H(q + vec2(1, 0)) - H(q - vec2(1, 0)), H(q + vec2(0, 1)) - H(q - vec2(0, 1))) * u_ppc * 0.25
           + vec2(H(q + vec2(3, 0)) - H(q - vec2(3, 0)), H(q + vec2(0, 3)) - H(q - vec2(0, 3))) * u_ppc * 0.0833;
    g += vec2(dFdx(grain), dFdy(grain)) * m * 1.2 * (w0 + w.g);
    vec3 L = normalize(vec3(u_sun * 0.95, 0.80)), n = normalize(vec3(-g, 1.0));
    float lit = max(dot(n, L), 0.0) / L.z - 1.0;
    lit = lit > 0.0 ? lit * 0.62 : lit * 0.85;
    float shad = 0.0, veil = 0.0;
    vec2 tall = vec2(0.0, 0.02);
    for (int k = 1; k <= u_steps; k++) {
        float s = float(k) * float(k) * 0.0018 + 0.012;
        float up = H(q + u_sun * s * u_ppc), over = up - h - s * 0.84;
        shad = max(shad, clamp(over / (0.03 + s * 0.22), 0.0, 1.0));
        float soft = clamp(over / (0.04 + s * 0.4), 0.0, 1.0);
        veil = max(veil, soft);
        tall += vec2(up, 1.0) * soft;
    }
    // Тень холма на открытой земле — лёгкая дымка: плотная читалась бы провалом.
    float open = smoothstep(0.15, 0.6, tall.x / tall.y) * (1.0 - smoothstep(0.02, 0.25, deep));
    shad = mix(shad, veil * 0.85, open);
    float occ = 0.0;
    for (int k = 0; k < 10; k++) {
        float a = float(k) * 2.4;
        occ += max(0.0, H(q + vec2(cos(a), sin(a)) * (0.10 + 0.035 * float(k)) * u_ppc) - h);
    }
    occ = 1.0 - exp(-occ / 10.0 * 5.0);
    float dark = 1.0 - (1.0 - clamp(-lit, 0.0, 1.0)) * (1.0 - shad * 0.55) * (1.0 - occ * 0.6);
    vec3 damp = five3(w0, w, vec3(0.70, 0.80, 0.72), vec3(0.74, 0.72, 0.72), vec3(0.76, 0.77, 0.80), vec3(0.88, 0.92, 0.98), vec3(0.84, 0.80, 0.76));
    vec3 tint = five3(w0, w, vec3(0.50, 0.55, 0.62), vec3(0.50, 0.50, 0.58), vec3(0.48, 0.50, 0.58), vec3(0.60, 0.70, 0.88), vec3(0.62, 0.54, 0.52));
    vec3 rock = five3(w0, w, vec3(1.0), vec3(1.0), vec3(1.0), vec3(1.18, 1.22, 1.30), vec3(1.12, 1.0, 0.84));
    float wet = five(w0, w, 0.45, 0.35, 0.40, 0.10, 0.30), sink = five(w0, w, 0.0, 0.0, 0.0, 0.5, 0.3);
    low *= mix(1.0, 1.0 - wet, smoothstep(0.0, 0.45, deep));
    top *= mix(vec3(1.0), damp, clamp(smoothstep(0.02, 0.34, deep) * shade * 1.6, 0.0, 1.0));
    vec3 c = mix(top, low, m);
    // Камешки — в светлоту земли вокруг: на тёмном лугу белые крапины лезли бы в глаза.
    float near = st > 0.2 ? mix(0.7, clamp(around(q) / 0.4, 0.4, 1.0), whole(p)) : 1.0;
    if (st > 0.2) c = mix(mix(vec3(0.46, 0.44, 0.41), vec3(0.62, 0.60, 0.56), st) * mix(1.0, near, 0.75) * (0.9 + grain * 1.5) * rock * mix(vec3(1.0), top / max(dot(top, LUMA), 0.05), 0.18), top, sink);
    float a = shade * 1.9;
    c *= mix(vec3(1.0), tint * mix(0.62, 0.78, open), clamp(dark * a, 0.0, 1.0));
    c *= 1.0 + max(lit, 0.0) * a * 0.75;
    // Глубже пяти футов одной тени мало: дно темнеет тем сильнее, чем меньше неба видно из-за
    // стен. А высокое чуть светлее: бугор на бугре иначе теряется в пестроте травы.
    float far = smoothstep(0.85, 2.0, deep), force = clamp(shade * 2.0, 0.0, 1.0);
    if (far > 0.0) {
        float walls = 0.0;
        for (int k = 0; k < 12; k++) {
            float a = (float(k) + 0.5) * 0.5236, up = 0.0;
            for (int j = 1; j <= 4; j++) {
                float s = float(j) * (0.42 + 0.06 * float(k % 3));
                up = max(up, (H(q + vec2(cos(a), sin(a)) * s * u_ppc) - h) / s);
            }
            walls += up / sqrt(1.0 + up * up) / 12.0;
        }
        c *= 1.0 - force * far * (0.18 + 0.62 * walls);
    }
    c *= 1.0 + 0.24 * force * smoothstep(0.25, 1.8, h);
    // Бровка высокого места: свет по кромке отделяет вершину от склона.
    float brow = 0.0;
    if (h > 0.2) for (int k = 0; k < 8; k++) {
        float a = float(k) * 0.7854;
        brow += (h - H(q + vec2(cos(a), sin(a)) * 0.2 * u_ppc)) / 8.0;
    }
    c *= 1.0 + 0.26 * force * smoothstep(0.02, 0.14, brow) * smoothstep(0.25, 0.8, h) * (1.0 - 0.6 * shad);
    o = vec4(mix(raw, c, cover), part);
}
"#;

/// Налитое в ямы ([`crate::pools`]) — поверх готового рельефа: сухое дно к этому времени уже на
/// экране, и копия берётся с него заново. Берег — где земля, та же самая, доходит до уровня,
/// поэтому он повторяет яму до точки. У каждой картинки жидкости — свой проход.
const LIQUID: &str = r#"
uniform highp usampler2D u_h;
uniform sampler2D u_soil, u_pools;
uniform vec2 u_soil_per, u_shift, u_sun;
uniform ivec2 u_h_size;
uniform int u_slot, u_steps;
out vec4 o;
float H(vec2 q) { return float(texelFetch(u_h, clamp(ivec2(floor(q - u_shift)), ivec2(0), u_h_size - 1), 0).r) / 65535.0 * (2.0 * u_range) - u_range; }
// Клеток до берега: внутри больше нуля. И которая это лужа.
float shore(vec2 p, out int k) {
    vec2 t = p * u_field_per - u_field_at - 0.5;
    ivec2 at = ivec2(floor(t)), top = textureSize(u_whose, 0) - 1;
    vec2 f = t - vec2(at);
    float s = 0.0, most = 0.0;
    k = -1;
    for (int j = 0; j < 2; j++) for (int i = 0; i < 2; i++) {
        vec4 v = texelFetch(u_whose, clamp(at + ivec2(i, j), ivec2(0), top), 0);
        s += v.a * (i == 0 ? 1.0 - f.x : f.x) * (j == 0 ? 1.0 - f.y : f.y);
        if (v.a > most) { most = v.a; k = int(v.b * 255.0 + 0.5) - 1; }
    }
    return (s * 255.0 - 128.0) / 48.0;
}
// Ряска: пятнами и у берега гуще.
float weed(vec2 p, float inner) {
    // Мелочь — с повёрнутых сеток: на прямой листики встали бы квадратиками.
    float fine = smoothstep(14.0, 40.0, u_ppc);
    float w = noise(p / 0.42, 401) * 2.4 + noise(mat2(0.8, 0.6, -0.6, 0.8) * p / 0.14, 411) * 1.3 + 1.1 * exp(-inner / 0.325) - 0.35;
    w += (noise(mat2(0.6, 0.8, -0.8, 0.6) * p / 0.05, 421) + noise(mat2(0.96, -0.28, 0.28, 0.96) * p / 0.031, 423)) * 0.9 * fine;
    return smoothstep(0.35, 0.75, w) * smoothstep(0.012, 0.062, inner);
}
void main() {
    vec2 q = gl_FragCoord.xy, p = cell(q);
    int k;
    float s = shore(p, k);
    if (k < 0) discard;
    // Уровень, вид (0 — вода, 1 — лава, 2 — болото), картинка, мутность; цвет дна сквозь неё.
    vec4 a = texelFetch(u_pools, ivec2(k, 0), 0), b = texelFetch(u_pools, ivec2(k, 1), 0);
    bool lava = a.g > 0.5 && a.g < 1.5, swamp = a.g > 1.5;
    if (int(a.b + 0.5) != u_slot || (!lava && s < -0.35)) discard;
    vec4 land = land_at(u_land, p);
    // Яма упёрлась в озеро: склон там сходит на нет, а налитое доходит до самой его воды.
    float lake = smoothstep(0.0, 0.35, land.a);
    float cover = (1.0 - smoothstep(0.75, 1.0, land.a)) * smoothstep(0.96, 1.0, land.b);
    if (cover <= 0.0) discard;
    float level = a.r, d = level - H(q);
    float steep = length(vec2(H(q + vec2(1, 0)) - H(q - vec2(1, 0)), H(q + vec2(0, 1)) - H(q - vec2(0, 1)))) * 0.5;
    // Соседняя яма бывает ниже уровня, но в неё не налито.
    float in_ = clamp(d / max(steep * 1.2, 2e-4) + 0.5, 0.0, 1.0) * smoothstep(-0.3, -0.12, s);
    in_ = max(in_, lake * smoothstep(-0.03, 0.03, s));
    // До берега: вблизи — по самой земле, дальше — по полю.
    float cells = max(steep * u_ppc, 0.3), inner = clamp(d / cells, 0.0, max(s, 0.0) + 0.08), outer = clamp(-d / cells, 0.0, max(-s, 0.0) + 0.08);
    // То же по одному полю: камешки и травинки на дне до поверхности не достают.
    float even = mix(inner, max(s, 0.0), 0.85);
    vec2 uv = p * u_soil_per;
    vec3 raw = texelFetch(u_top, ivec2(floor(q) + u_copy), 0).rgb, tex = texture(u_soil, uv).rgb, c = raw, w;
    // Берег заслоняет солнце.
    float sh = 0.0;
    for (int n = 1, last = u_steps > 30 ? 18 : 12; n <= last; n++) {
        float t = float(n * n) * 0.0085 + 0.03;
        sh = max(sh, smoothstep(0.0, 0.08 + 0.2 * t, H(q + u_sun * t * u_ppc) - level - t * 0.62));
    }
    sh *= 1.0 - lake;
    if (lava) {
        float far = max(-s, outer), n = noise(mat2(0.8, 0.6, -0.6, 0.8) * p / 0.2, 301) * 1.9 + noise(mat2(0.6, -0.8, 0.8, 0.6) * p / 0.11, 305) * 1.1;
        n += (noise(mat2(0.96, 0.28, -0.28, 0.96) * p / 0.052, 311) * 0.8 + noise(mat2(0.6, 0.8, -0.8, 0.6) * p / 0.024, 313) * 0.5) * smoothstep(10.0, 30.0, u_ppc);
        // Остывшая корка по краю и трещины посередине.
        float crust = 1.0 - smoothstep(0.0, 0.11, even + n * 0.042);
        float crack = smoothstep(0.7, 1.6, n) * (0.35 + 0.65 * (1.0 - smoothstep(0.05, 0.43, even))) * 0.7;
        w = tex * vec3(1.0, 0.86, 0.7) * (1.0 - crust * 0.8) * (1.0 - crack) + vec3(0.16, 0.03, 0.01) * (crust * 0.75 + crack * 0.6);
        float near = 0.95 * exp(-1.15 * pow(far / 0.275, 1.6)) * (0.35 + 0.65 * exp(-far / 0.175));
        c = c * (1.0 + near * vec3(2.0, 0.62, 0.0)) + near * vec3(0.26, 0.055, 0.0);
    } else {
        // Мокрая кромка.
        c *= 1.0 - 0.42 * exp(-outer / 0.0625) * smoothstep(-0.35, -0.2, s);
        float n = dot(tex, LUMA) - dot(textureLod(u_soil, uv, 4.0).rgb, LUMA), deep = max(d, 0.0);
        // Дно видно сквозь рябь, но берега она не захватывает.
        vec2 at = clamp(q + vec2(n) * 0.32 * u_ppc * min(1.0, inner * 6.0), u_have.xy + 0.5, u_have.zw - 0.5);
        vec3 bed = textureLod(u_top, (at + u_copy) / vec2(textureSize(u_top, 0)), 0.0).rgb;
        vec3 body = swamp && b.a < 0.5 ? vec3(0.115, 0.12, 0.045) + n * 0.35 : tex + (swamp ? vec3(0.0) : vec3(0.0, 0.02, 0.025));
        float same = lake * smoothstep(0.0, 0.25, s), fog = max(1.0 - exp(-a.a * deep - 2.2 * deep * deep), same);
        w = bed * (1.0 - (1.0 - b.rgb) * min(1.0, fog * 2.4)) * (1.0 - fog) + body * fog;
        w += clamp(n, 0.0, 1.0) * (swamp ? 0.15 : 0.5) * vec3(0.75, 1.0, 1.0) * smoothstep(0.05, 0.5, deep) * (1.0 - same);
        if (swamp && b.a < 0.5) {
            float duck = weed(p, even), fine = smoothstep(14.0, 40.0, u_ppc);
            // Тень ряски на воде рядом с ней.
            w *= 1.0 - 0.35 * weed(p + vec2(u_sun.x, -u_sun.y) * 0.03, even) * (1.0 - duck);
            w = mix(w, vec3(0.30, 0.36, 0.10) * (0.74 + (0.32 * noise(mat2(0.8, 0.6, -0.6, 0.8) * p / 0.034, 441) + 0.28 * noise(mat2(0.6, -0.8, 0.8, 0.6) * p / 0.022, 443)) * fine), duck * 0.93);
        }
        w *= 1.0 - 0.42 * sh;
        // Блик по урезу воды, местами.
        float f = noise(p / 0.28, 431) * 2.4, r = (even - 0.05 - f * 0.0125) / 0.03;
        w += exp(-r * r) * smoothstep(-0.1, 1.3, f) * (1.0 - sh) * 0.8 * (swamp ? vec3(0.07, 0.075, 0.03) : vec3(0.16, 0.21, 0.20));
    }
    o = vec4(mix(raw, mix(c, w, in_), cover), 1.0);
}
"#;

/// Пустота под стеной, что висит над ямой ([`crate::dents::FOOTING`]), — поверх готовой земли и
/// воды, затемнением: рисунок дна остаётся. Всё — от глубины: у кромки ямы темноты нет, к середине
/// она уходит всё дальше под стену, а тень самой стены ложится на дно тем дальше, чем оно ниже.
/// `u_soil` здесь — сколько клеток до стены (внутри — меньше нуля).
const HOLLOW: &str = r#"
uniform highp usampler2D u_h;
uniform sampler2D u_soil;
uniform vec2 u_shift, u_sun;
uniform ivec2 u_h_size;
uniform float u_wave;
out vec4 o;
// Глубина под землёй вокруг.
float low(vec2 q) { return float(texelFetch(u_h, clamp(ivec2(floor(q - u_shift)), ivec2(0), u_h_size - 1), 0).g) / 65535.0 * (2.0 * u_range) - u_range; }
float wall(vec2 p) { return texture(u_soil, (p - u_land_at.xy) * u_land_at.zw).r; }
void main() {
    vec2 q = gl_FragCoord.xy, p = cell(q);
    float s = wall(p);
    if (s > 1.9) discard;
    vec4 land = land_at(u_land, p);
    float cover = smoothstep(0.0, 0.5, max(land.r, land.a)) * smoothstep(0.96, 1.0, land.b), deep = max(low(q), 0.0);
    if (cover <= 0.0 || deep <= 0.0) discard;
    // Насколько пусто под стеной в ближайшем её месте. По нескольким точкам: камешек или комок
    // под кромкой не рвёт темноту.
    vec2 e = vec2(0.09, 0.0), n = vec2(wall(p + e.xy) - wall(p - e.xy), wall(p + e.yx) - wall(p - e.yx));
    n = length(n) > 1e-4 ? normalize(n) : vec2(0.0);
    vec2 under = p - n * (max(s, 0.0) + 0.06), along = vec2(-n.y, n.x);
    float gap = 0.0;
    for (int k = -2; k <= 2; k++) {
        vec2 at = under + along * float(k) * 0.11 - n * (k % 2 == 0 ? 0.0 : 0.1);
        gap += low(q + (at - p) * vec2(u_ppc, -u_ppc)) / 5.0;
    }
    gap -= FOOTING;
    // Темнота из-под стены: вглубь — гуще и шире, край — живой, а не по линейке.
    float open = smoothstep(-0.03, 0.55, gap), own = smoothstep(0.05, 0.7, deep);
    float reach = (0.12 + 0.42 * clamp(gap, 0.0, 1.2)) * (1.0 + 0.45 * fbm(p / 0.5, 501));
    float x = max(s, 0.0) / reach;
    float dark = open * own * exp(-x * (0.55 + x));
    // Тень стены на дне: дальше — мягче.
    float thrown = 0.0, far = max(deep - 0.1, 0.0) * 0.85;
    vec2 sun = vec2(u_sun.x, -u_sun.y);
    for (int k = 1; k <= 12; k++) {
        float t = far * float(k) / 12.0, w = 0.05 + 0.3 * t;
        thrown = max(thrown, smoothstep(w, -w * 0.5, wall(p + sun * t)) * (1.0 - smoothstep(0.35, 1.0, float(k) / 12.0)));
    }
    // Тень и темнота не складываются: под стеной и так темно.
    float lost = 0.88 * dark, sunless = thrown * u_wave * smoothstep(0.1, 0.4, deep);
    lost = max(lost, sunless) + 0.35 * min(lost, sunless) * (1.0 - max(lost, sunless));
    // Не чёрная краска, а тёмная земля: в тени остаётся капля тёплого.
    o = vec4(vec3(0.016, 0.009, 0.004) * lost, lost);
    o *= cover;
}
"#;

/// До стольких клеток от стены известно расстояние до неё.
const BESIDE: f32 = 2.0;
/// Точек на клетку в текстуре расстояний до висящих стен.
const HUNG_PER: usize = 8;

/// Сколько клеток от точек сетки до края ближайшей стены: внутри стены — меньше нуля, дальше
/// [`BESIDE`] — ровно столько. `at` — угол сетки, `per` — точек на клетку.
fn beside(walls: &[(Segment, f32)], at: [f32; 2], [w, h]: [usize; 2], per: f32) -> Vec<f32> {
    let mut out = vec![BESIDE; w * h];
    for &((a, b), half) in walls {
        let far = half + BESIDE;
        let span = |k: usize, n: usize| {
            let to = |v: f32| ((v - at[k]) * per).clamp(0.0, n as f32) as usize;
            to(a[k].min(b[k]) - far)..to(a[k].max(b[k]) + far + 1.0 / per)
        };
        for y in span(1, h) {
            for x in span(0, w) {
                let p = [at[0] + (x as f32 + 0.5) / per, at[1] + (y as f32 + 0.5) / per];
                let d = &mut out[y * w + x];
                *d = d.min(segment_distance(p, a, b) - half);
            }
        }
    }
    out
}

/// Кусок поля под окном: какие куски масок в нём и что из них уже у видеокарты.
#[derive(Default)]
struct Window {
    /// Кусок маски в углу, кусков по сторонам, каждая какая точка поля.
    at: [usize; 5],
    size: [usize; 2],
    /// Маски, какими их видеокарта уже знает (номера — как у [`Dents::masks`]): с ними
    /// сравнивается каждый кадр, и собирается только то, что поменялось.
    was: HashMap<usize, Mask>,
    /// Листов у слоёв поверх основы, по два слоя на лист. Место — сразу под все слои: новый
    /// слой посреди мазка не должен пересобирать всё поле.
    sheets: usize,
    /// Листы только что понадобились: у видеокарты их ещё нет.
    fresh_sheets: bool,
    /// Не отданное видеокарте. Кадр egui может пропасть непоказанным, поэтому забирает его
    /// само рисование.
    pending: Vec<Patch>,
    fresh: bool,
    land_key: u64,
    land: Option<Ground>,
    /// Поле, чей вид у его точек с номерами слоёв, сами слои и земля у края ям.
    field: Option<[glow::Texture; 4]>,
    lands: Option<[glow::Texture; 2]>,
    /// Висящие стены: отпечаток, рамка на карте (нет стен — нет и её), новые расстояния до них
    /// ([`beside`]) со сторонами и сама текстура.
    hung_key: u64,
    hung_rect: Option<[f32; 4]>,
    hung: Option<([usize; 2], Vec<f32>)>,
    beside: Option<glow::Texture>,
}

/// Новое содержимое прямоугольника одной из текстур.
struct Patch {
    at: [usize; 2],
    size: [usize; 2],
    what: What,
}

enum What {
    /// Сила, высота, неровность и вытоптанность точек.
    Field(Vec<f32>),
    /// По четыре байта на точку: чей вид, какие слои рядом, какая лужа и докуда до её берега.
    Marks(Vec<u8>),
    /// Земля у края ям (см. [`brink`]).
    Brink(Vec<f32>),
    /// Лист слоёв с его номером: сила и высота одного, сила и высота другого.
    Sheet(usize, Vec<f32>),
}

/// Что рисовать в этом кадре.
struct Frame {
    /// Виды для видеокарты: этажа, потом свои у мазков (см. `look` в шейдере).
    looks: Vec<[f32; 4]>,
    wave: f32,
    /// Слоёв поверх основы; бывают ли большие перепады и докуда они сказываются.
    layers: usize,
    tall: bool,
    /// Выше и ниже этого, клетки, земли в кадре не бывает.
    range: f32,
    reach: f32,
    /// Точка карты в левом верхнем углу окна программы и точек egui на клетку.
    origin: [f32; 2],
    scale: f32,
    /// Прямоугольник карты, где есть что рисовать.
    rect: [f32; 4],
    /// К солнцу, ось вниз.
    sun: [f32; 2],
    soils: Vec<Soil>,
    /// Лужи для видеокарты (см. `LIQUID`) и картинки жидкостей: где на карте и клеток на плитку.
    pools: Vec<[f32; 4]>,
    liquids: Vec<Liquid>,
    /// Насколько темна тень стены на дне ямы под ней.
    cast: f32,
}

/// Картинка налитой жидкости: клеток на плитку и прямоугольник карты, где она есть.
#[derive(Clone, Copy)]
pub struct Liquid {
    pub picture: (egui::TextureId, [f32; 2]),
    pub rect: [f32; 4],
}

/// Картинки голой земли: что под травой и камнем, что под снегом; клеток на плитку.
#[derive(Clone, Copy)]
pub struct Soil {
    pub soil: (egui::TextureId, [f32; 2]),
    pub frost: (egui::TextureId, [f32; 2]),
    /// Выбрана руками: одна на всякую землю.
    pub own: bool,
}

struct Program {
    id: glow::Program,
    at: HashMap<&'static str, glow::UniformLocation>,
}

struct Gpu {
    height: Program,
    light: Program,
    /// Собирается с первой лужей; `None` — ещё не нужен.
    liquid: Option<Program>,
    /// То же с первой стеной над ямой.
    hollow: Option<Program>,
    pools: glow::Texture,
    vao: glow::VertexArray,
    fbo: glow::Framebuffer,
    copy: (glow::Texture, [i32; 2]),
    h: (glow::Texture, [i32; 2]),
    looks: glow::Texture,
    /// Самая большая сторона текстуры, какую держит видеокарта.
    most: i32,
}

const UNIFORMS: [&str; 32] = [
    "u_base", "u_ppc", "u_blur", "u_copy", "u_have", "u_top", "u_land", "u_kind", "u_land_at", "u_field", "u_shift", "u_field_at", "u_field_per", "u_wave", "u_h", "u_soil", "u_frost", "u_soil_per", "u_frost_per", "u_sun", "u_h_size", "u_own", "u_whose", "u_looks",
    "u_styled", "u_slot", "u_over", "u_layers", "u_range", "u_steps", "u_brink", "u_pools",
];

unsafe fn program(gl: &glow::Context, body: &str) -> Result<Program, String> {
    unsafe {
        let make = |kind: u32, text: String| -> Result<glow::Shader, String> {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &text);
            gl.compile_shader(s);
            if gl.get_shader_compile_status(s) { Ok(s) } else { Err(gl.get_shader_info_log(s)) }
        };
        let (vs, fs) = (make(glow::VERTEX_SHADER, format!("{VERSION}{VERTEX}"))?, make(glow::FRAGMENT_SHADER, format!("{VERSION}{COMMON}{body}"))?);
        let id = gl.create_program()?;
        gl.attach_shader(id, vs);
        gl.attach_shader(id, fs);
        gl.link_program(id);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(id) {
            return Err(gl.get_program_info_log(id));
        }
        let at = UNIFORMS.iter().filter_map(|n| Some((*n, gl.get_uniform_location(id, n)?))).collect();
        Ok(Program { id, at })
    }
}

unsafe fn texture(gl: &glow::Context, min: u32, mag: u32) -> Result<glow::Texture, String> {
    unsafe { texture_of(gl, glow::TEXTURE_2D, min, mag) }
}

unsafe fn texture_of(gl: &glow::Context, what: u32, min: u32, mag: u32) -> Result<glow::Texture, String> {
    unsafe {
        let t = gl.create_texture()?;
        gl.bind_texture(what, Some(t));
        for (k, v) in [(glow::TEXTURE_MIN_FILTER, min), (glow::TEXTURE_MAG_FILTER, mag), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
            gl.tex_parameter_i32(what, k, v as i32);
        }
        Ok(t)
    }
}

impl Program {
    unsafe fn f(&self, gl: &glow::Context, name: &str, v: &[f32]) {
        let at = self.at.get(name);
        unsafe {
            match v {
                [a] => gl.uniform_1_f32(at, *a),
                [a, b] => gl.uniform_2_f32(at, *a, *b),
                [a, b, c, d] => gl.uniform_4_f32(at, *a, *b, *c, *d),
                _ => unreachable!("такого числа у шейдера нет"),
            }
        }
    }

    unsafe fn unit(&self, gl: &glow::Context, name: &str, unit: i32) {
        unsafe { gl.uniform_1_i32(self.at.get(name), unit) };
    }
}

impl Gpu {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let (height, light) = (program(gl, HEIGHT)?, program(gl, LIGHT)?);
            let copy = (texture(gl, glow::LINEAR_MIPMAP_LINEAR, glow::LINEAR)?, [0, 0]);
            let h = (texture(gl, glow::NEAREST, glow::NEAREST)?, [0, 0]);
            let looks = texture(gl, glow::NEAREST, glow::NEAREST)?;
            let pools = texture(gl, glow::NEAREST, glow::NEAREST)?;
            let most = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).max(2048) / ALIGN * ALIGN;
            Ok(Self { height, light, liquid: None, hollow: None, pools, vao: gl.create_vertex_array()?, fbo: gl.create_framebuffer()?, copy, h, looks, most })
        }
    }

    /// Рабочая текстура не меньше `need`: растёт, но не усыхает, пока меняется окно.
    unsafe fn room(gl: &glow::Context, t: &mut (glow::Texture, [i32; 2]), need: [i32; 2], heights: bool) {
        if t.1[0] >= need[0] && t.1[1] >= need[1] {
            return;
        }
        let size = [0, 1].map(|k| (need[k].max(t.1[k]) + ALIGN - 1) / ALIGN * ALIGN);
        let (inner, format, kind) = if heights { (glow::RGBA16UI, glow::RGBA_INTEGER, glow::UNSIGNED_SHORT) } else { (glow::RGB8, glow::RGB, glow::UNSIGNED_BYTE) };
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(t.0));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, inner as i32, size[0], size[1], 0, format, kind, glow::PixelUnpackData::Slice(None));
        }
        t.1 = size;
    }

    unsafe fn draw(&mut self, gl: &glow::Context, win: &mut Window, frame: &Frame, info: &egui::PaintCallbackInfo, screen: Option<glow::Framebuffer>, soils: &[[glow::Texture; 2]], liquids: &[glow::Texture]) {
        let (Some([field, whose, over, brink]), Some(lands)) = (win.field, win.lands) else { return };
        let ppc = frame.scale * info.pixels_per_point;
        let [sw, sh] = info.screen_size_px.map(|v| v as i32);
        // Точка карты в нижнем левом углу окна: у видеокарты ось вверх.
        let base = [frame.origin[0], frame.origin[1] + sh as f32 / ppc];
        let clip = info.clip_rect_in_pixels();
        let to = |v: f32, o: f32| ((v - o) * ppc) as f64;
        let x0 = (to(frame.rect[0], base[0]).floor() as i32).max(clip.left_px).max(0);
        let x1 = (to(frame.rect[2], base[0]).ceil() as i32).min(clip.left_px + clip.width_px).min(sw);
        let y0 = ((-to(frame.rect[3], base[1])).floor() as i32).max(clip.from_bottom_px).max(0);
        let y1 = ((-to(frame.rect[1], base[1])).ceil() as i32).min(clip.from_bottom_px + clip.height_px).min(sh);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // Запас вокруг: тень и свет берут высоту соседей и за краем видимого.
        let pad = ((frame.reach * ppc).ceil() as i32).min(if frame.tall { 900 } else { 700 }).min((self.most - (x1 - x0).max(y1 - y0)) / 2).max(4);
        let blur = (ppc / 8.0).log2().max(0.0);
        // Копия экрана — тоже с запасом: иначе у края не с чем сравнить светлоту. Но не дальше
        // холста: за ним панели, и край земли светлел бы от них.
        let (cx0, cy0) = ((x0 - pad).max(clip.left_px).max(0), (y0 - pad).max(clip.from_bottom_px).max(0));
        let (cx1, cy1) = ((x1 + pad).min(clip.left_px + clip.width_px).min(sw), (y1 + pad).min(clip.from_bottom_px + clip.height_px).min(sh));
        // Сетка размытия привязана к карте: при сдвиге карты край ямы не дрожит.
        let ax = ((base[0] * ppc).round() as i32 + cx0).rem_euclid(ALIGN);
        let ay = (cy0 - (base[1] * ppc).round() as i32).rem_euclid(ALIGN);
        let hsize = [x1 - x0 + 2 * pad, y1 - y0 + 2 * pad];
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.color_mask(true, true, true, true);
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            Self::room(gl, &mut self.copy, [cx1 - cx0 + ax, cy1 - cy0 + ay], false);
            Self::room(gl, &mut self.h, hsize, true);
            gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.copy.0));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, ax, ay, cx0, cy0, cx1 - cx0, cy1 - cy0);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, if blur > 0.0 { 1000 } else { 0 });
            if blur > 0.0 {
                gl.generate_mipmap(glow::TEXTURE_2D);
            }

            for (unit, t) in [(0, self.copy.0), (1, lands[0]), (2, lands[1]), (3, field), (7, whose), (8, self.looks), (10, brink)] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
            }
            gl.active_texture(glow::TEXTURE9);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(over));
            gl.active_texture(glow::TEXTURE8);
            let bytes = std::slice::from_raw_parts(frame.looks.as_ptr().cast::<u8>(), size_of_val(frame.looks.as_slice()));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA32F as i32, (frame.looks.len() / 2) as i32, 2, 0, glow::RGBA, glow::FLOAT, glow::PixelUnpackData::Slice(Some(bytes)));
            let [cx, cy, nx, ny, step] = win.at;
            let per = PER as f32 / step as f32;
            let corner = [cx as f32 * CHUNK_CELLS, cy as f32 * CHUNK_CELLS];
            let span = [nx as f32 * CHUNK_CELLS, ny as f32 * CHUNK_CELLS];
            let same = |p: &Program| {
                gl.use_program(Some(p.id));
                p.f(gl, "u_base", &base);
                p.f(gl, "u_ppc", &[ppc]);
                p.f(gl, "u_blur", &[blur]);
                p.f(gl, "u_copy", &[(ax - cx0) as f32, (ay - cy0) as f32]);
                p.f(gl, "u_have", &[cx0 as f32, cy0 as f32, cx1 as f32, cy1 as f32]);
                p.f(gl, "u_land_at", &[corner[0], corner[1], 1.0 / span[0], 1.0 / span[1]]);
                p.f(gl, "u_shift", &[(x0 - pad) as f32, (y0 - pad) as f32]);
                p.f(gl, "u_field_per", &[per]);
                p.f(gl, "u_field_at", &[corner[0] * per, corner[1] * per]);
                p.unit(gl, "u_styled", (frame.looks.len() > 2) as i32);
                p.unit(gl, "u_layers", frame.layers as i32);
                p.f(gl, "u_range", &[frame.range]);
                p.unit(gl, "u_steps", if frame.tall { 40 } else { 26 });
                for (unit, name) in ["u_top", "u_land", "u_kind", "u_field", "u_soil", "u_frost", "u_h", "u_whose", "u_looks", "u_over", "u_brink"].into_iter().enumerate() {
                    p.unit(gl, name, unit as i32);
                }
            };

            // Высота — в свою текстуру.
            same(&self.height);
            self.height.f(gl, "u_wave", &[frame.wave]);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(self.h.0), 0);
            gl.viewport(0, 0, hsize[0], hsize[1]);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);

            // Свет — на экран.
            gl.active_texture(glow::TEXTURE6);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.h.0));
            same(&self.light);
            let tile = |t: [f32; 2]| [1.0 / t[0], 1.0 / t[1]];
            self.light.f(gl, "u_sun", &[frame.sun[0], -frame.sun[1]]);
            gl.uniform_2_i32(self.light.at.get("u_h_size"), hsize[0], hsize[1]);
            gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            gl.viewport(0, 0, sw, sh);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(x0, y0, x1 - x0, y1 - y0);
            if soils.len() > 1 {
                // Прозрачность самого экрана проходы не трогают.
                gl.enable(glow::BLEND);
                gl.blend_equation(glow::FUNC_ADD);
                gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ZERO, glow::ONE);
            }
            for (slot, (s, pictures)) in frame.soils.iter().zip(soils).enumerate() {
                for (unit, t) in [(4, pictures[0]), (5, pictures[1])] {
                    gl.active_texture(glow::TEXTURE0 + unit);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                }
                self.light.f(gl, "u_soil_per", &tile(s.soil.1));
                self.light.f(gl, "u_frost_per", &tile(s.frost.1));
                self.light.unit(gl, "u_own", s.own as i32);
                self.light.unit(gl, "u_slot", if soils.len() > 1 { slot as i32 } else { -1 });
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }

            // Налитое — поверх готовой земли: копия экрана нужна уже с ней.
            if let Some(liquid) = self.liquid.as_ref().filter(|_| !liquids.is_empty()) {
                gl.disable(glow::BLEND);
                gl.active_texture(glow::TEXTURE0);
                gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, ax, ay, cx0, cy0, cx1 - cx0, cy1 - cy0);
                gl.active_texture(glow::TEXTURE5);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.pools));
                let bytes = std::slice::from_raw_parts(frame.pools.as_ptr().cast::<u8>(), size_of_val(frame.pools.as_slice()));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA32F as i32, (frame.pools.len() / 2) as i32, 2, 0, glow::RGBA, glow::FLOAT, glow::PixelUnpackData::Slice(Some(bytes)));
                same(liquid);
                liquid.unit(gl, "u_pools", 5);
                liquid.f(gl, "u_sun", &[frame.sun[0], -frame.sun[1]]);
                gl.uniform_2_i32(liquid.at.get("u_h_size"), hsize[0], hsize[1]);
                gl.active_texture(glow::TEXTURE4);
                for (slot, (l, picture)) in frame.liquids.iter().zip(liquids).enumerate() {
                    let (lx0, lx1) = ((to(l.rect[0], base[0]).floor() as i32).max(x0), (to(l.rect[2], base[0]).ceil() as i32).min(x1));
                    let (ly0, ly1) = (((-to(l.rect[3], base[1])).floor() as i32).max(y0), ((-to(l.rect[1], base[1])).ceil() as i32).min(y1));
                    if lx1 <= lx0 || ly1 <= ly0 {
                        continue;
                    }
                    gl.scissor(lx0, ly0, lx1 - lx0, ly1 - ly0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(*picture));
                    liquid.f(gl, "u_soil_per", &tile(l.picture.1));
                    liquid.unit(gl, "u_slot", slot as i32);
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
            }

            // Пустота под стенами — последней: темно и над водой.
            if let (Some(hollow), Some(r), Some(t)) = (&self.hollow, win.hung_rect, win.beside) {
                let (rx0, rx1) = ((to(r[0], base[0]).floor() as i32).max(x0), (to(r[2], base[0]).ceil() as i32).min(x1));
                let (ry0, ry1) = (((-to(r[3], base[1])).floor() as i32).max(y0), ((-to(r[1], base[1])).ceil() as i32).min(y1));
                if rx1 > rx0 && ry1 > ry0 {
                    gl.scissor(rx0, ry0, rx1 - rx0, ry1 - ry0);
                    gl.enable(glow::BLEND);
                    gl.blend_equation(glow::FUNC_ADD);
                    gl.blend_func_separate(glow::ONE, glow::ONE_MINUS_SRC_ALPHA, glow::ZERO, glow::ONE);
                    gl.active_texture(glow::TEXTURE4);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    same(hollow);
                    hollow.f(gl, "u_wave", &[frame.cast]);
                    hollow.f(gl, "u_sun", &[frame.sun[0], -frame.sun[1]]);
                    gl.uniform_2_i32(hollow.at.get("u_h_size"), hsize[0], hsize[1]);
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
            }

            // Свои текстуры не остаются привязанными: egui пользуется только нулевой.
            gl.active_texture(glow::TEXTURE9);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, None);
            for unit in (0..11).rev() {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.bind_vertex_array(None);
        }
    }
}

impl Window {
    /// Вернуть видеокарте память; понадобится снова — соберётся заново.
    unsafe fn free(&mut self, gl: &glow::Context) {
        let was = std::mem::take(self);
        was.field.into_iter().flatten().chain(was.lands.into_iter().flatten()).chain(was.beside).for_each(|t| unsafe { gl.delete_texture(t) });
    }

    /// Отдать видеокарте накопленное.
    unsafe fn upload(&mut self, gl: &glow::Context) -> Result<(), String> {
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let (w, h) = (self.size[0] as i32, self.size[1] as i32);
            let floats = |v: &[f32]| std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), size_of_val(v));
            if self.fresh || self.fresh_sheets || self.field.is_none() {
                let [t, whose, over, brink] = match self.field {
                    Some(t) => t,
                    None => [texture(gl, glow::LINEAR, glow::LINEAR)?, texture(gl, glow::NEAREST, glow::NEAREST)?, texture_of(gl, glow::TEXTURE_2D_ARRAY, glow::LINEAR, glow::LINEAR)?, texture(gl, glow::LINEAR, glow::LINEAR)?],
                };
                self.field = Some([t, whose, over, brink]);
                let zero = vec![0u8; self.size[0] * self.size[1] * 8];
                if self.fresh {
                    gl.bind_texture(glow::TEXTURE_2D, Some(whose));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&zero[..self.size[0] * self.size[1] * 4])));
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA16F as i32, w, h, 0, glow::RGBA, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(Some(&zero)));
                    let [w, h] = self.brink();
                    gl.bind_texture(glow::TEXTURE_2D, Some(brink));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R16F as i32, w as i32, h as i32, 0, glow::RED, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(Some(&zero[..w * h * 2])));
                }
                // Слоёв нет — остаётся лист в одну точку: место в памяти не занято.
                let [ow, oh] = if self.sheets == 0 { [1, 1] } else { [w, h] };
                gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(over));
                gl.tex_image_3d(glow::TEXTURE_2D_ARRAY, 0, glow::RGBA16F as i32, ow, oh, self.sheets.max(1) as i32, 0, glow::RGBA, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(None));
                for k in 0..self.sheets {
                    gl.tex_sub_image_3d(glow::TEXTURE_2D_ARRAY, 0, 0, 0, k as i32, w, h, 1, glow::RGBA, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(Some(&zero)));
                }
                self.fresh_sheets = false;
                self.fresh = false;
            }
            let Some([field, whose, over, brink]) = self.field else { return Ok(()) };
            for p in self.pending.drain(..) {
                let ([x, y], [w, h]) = (p.at.map(|v| v as i32), p.size.map(|v| v as i32));
                match &p.what {
                    What::Marks(v) => {
                        gl.bind_texture(glow::TEXTURE_2D, Some(whose));
                        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, x, y, w, h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(v)));
                    }
                    What::Brink(v) => {
                        gl.bind_texture(glow::TEXTURE_2D, Some(brink));
                        let bytes = std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), size_of_val(v.as_slice()));
                        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, x, y, w, h, glow::RED, glow::FLOAT, glow::PixelUnpackData::Slice(Some(bytes)));
                    }
                    What::Field(v) => {
                        gl.bind_texture(glow::TEXTURE_2D, Some(field));
                        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, x, y, w, h, glow::RGBA, glow::FLOAT, glow::PixelUnpackData::Slice(Some(floats(v))));
                    }
                    What::Sheet(k, v) => {
                        gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(over));
                        gl.tex_sub_image_3d(glow::TEXTURE_2D_ARRAY, 0, x, y, *k as i32, w, h, 1, glow::RGBA, glow::FLOAT, glow::PixelUnpackData::Slice(Some(floats(v))));
                    }
                }
            }
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, None);
            if let Some(([w, h], v)) = self.hung.take() {
                let t = match self.beside {
                    Some(t) => t,
                    None => texture(gl, glow::LINEAR, glow::LINEAR)?,
                };
                self.beside = Some(t);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R16F as i32, w as i32, h as i32, 0, glow::RED, glow::FLOAT, glow::PixelUnpackData::Slice(Some(floats(&v))));
            }
            if let Some(g) = self.land.take() {
                let ts = match self.lands {
                    Some(t) => t,
                    None => [texture(gl, glow::LINEAR, glow::LINEAR)?, texture(gl, glow::LINEAR, glow::LINEAR)?],
                };
                self.lands = Some(ts);
                for (t, data) in ts.into_iter().zip([&g.land, &g.kinds]) {
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, g.w as i32, g.h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(data)));
                }
            }
        }
        Ok(())
    }
}

/// Прямоугольник поля: угол и стороны в точках поля, каждая — `step` точек маски.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub x: isize,
    pub y: isize,
    pub w: usize,
    pub h: usize,
    pub step: usize,
}

impl Area {
    /// С полем в `pad` точек вокруг.
    fn padded(self, pad: usize) -> Self {
        Self { x: self.x - pad as isize, y: self.y - pad as isize, w: self.w + 2 * pad, h: self.h + 2 * pad, ..self }
    }

    /// Все точки маски под прямоугольником.
    fn points(self, m: &Mask, edge: bool) -> Option<Vec<u8>> {
        let s = self.step;
        m.window(self.x * s as isize, self.y * s as isize, self.w * s, self.h * s, edge)
    }

    /// Какие из них берёт точка поля: до 16, ровно по всей её площади. Места — от первой.
    fn picks(self) -> Vec<usize> {
        let n = self.step.min(4);
        (0..n * n).map(|k| k / n * self.step / n * self.w * self.step + k % n * self.step / n).collect()
    }

    fn first(self, k: usize) -> usize {
        k / self.w * self.step * self.w * self.step + k % self.w * self.step
    }
}

/// Числа маски по точкам поля. За краем карты — крайняя точка: у рамки не должно быть ложного
/// склона.
pub(crate) fn thin(m: &Mask, area: Area, of: impl Fn(u8) -> f32) -> Vec<f32> {
    let of: Vec<f32> = (0..=255).map(of).collect();
    let Some(p) = area.points(m, true) else { return vec![of[0]; area.w * area.h] };
    if area.step == 1 {
        return p.into_iter().map(|v| of[v as usize]).collect();
    }
    let picks = area.picks();
    (0..area.w * area.h).map(|k| picks.iter().map(|o| of[p[area.first(k) + o] as usize]).sum::<f32>() / picks.len() as f32).collect()
}

pub(crate) fn part(v: u8) -> f32 {
    v as f32 / 255.0
}

/// Сила и высота слоя по точкам поля. Сила хранится байтом; сглаживание по соседям прячет
/// ступеньки пологих склонов, издалека оно не нужно.
pub(crate) fn coat(l: &Layer, area: Area) -> [Vec<f32>; 2] {
    let power = match (area.step, area.padded(1).points(&l.power, true)) {
        (1, None) => vec![0.0; area.w * area.h],
        (1, Some(p)) => {
            let side = area.w + 2;
            // Три строки подряд — сперва вниз, потом вбок.
            let mut tall = vec![0u16; side];
            let mut out = Vec::with_capacity(area.w * area.h);
            // За краем карты — сглаженное значение самого края.
            let last = |from: isize, n: usize, size: usize| (size as isize - 1 - from).clamp(0, n as isize - 1) as usize;
            let (right, low) = (last(area.x, area.w, l.power.w), last(area.y, area.h, l.power.h));
            for y in 0..area.h {
                if y > low {
                    out.extend_from_within(low * area.w..(low + 1) * area.w);
                    continue;
                }
                let rows = &p[y * side..(y + 3) * side];
                let (a, rest) = rows.split_at(side);
                let (b, c) = rest.split_at(side);
                for (t, ((a, b), c)) in tall.iter_mut().zip(a.iter().zip(b).zip(c)) {
                    *t = *a as u16 + 2 * *b as u16 + *c as u16;
                }
                out.extend(tall.windows(3).map(|t| (t[0] + 2 * t[1] + t[2]) as f32 / (16.0 * 255.0)));
                let edge = out[y * area.w + right];
                out[y * area.w + right + 1..].fill(edge);
            }
            out
        }
        _ => thin(&l.power, area, part),
    };
    let mut cells = thin(&l.depth, area, crate::dents::cells_of);
    if let Some(m) = &l.more {
        cells.iter_mut().zip(thin(m, area, crate::dents::cells_of)).for_each(|(a, b)| *a += b);
    }
    [power, cells]
}

/// Четыре числа на точку — из четырёх рядов.
fn weave([a, b]: [Vec<f32>; 2], [c, d]: [Vec<f32>; 2]) -> Vec<f32> {
    let mut out = Vec::with_capacity(a.len() * 4);
    for ((a, b), (c, d)) in a.into_iter().zip(b).zip(c.into_iter().zip(d)) {
        out.extend_from_slice(&[a, b, c, d]);
    }
    out
}

/// Номера масок налитого среди остальных ([`Dents::masks`]).
const POOLS: usize = 1000;

/// Какая лужа ближе всех к точке поля (с единицы) и байт её берега.
fn pooled(d: &Dents, area: Area) -> Vec<[u8; 2]> {
    let mut out = vec![[0u8; 2]; area.w * area.h];
    for (k, p) in d.pools.iter().enumerate().take(255) {
        let Some(v) = area.points(&p.shore, true) else { continue };
        for (q, o) in out.iter_mut().enumerate() {
            let v = v[area.first(q) + (area.step / 2) * (area.w * area.step + 1)];
            if v > o[1] {
                *o = [k as u8 + 1, v];
            }
        }
    }
    out
}

/// Запас [`HALO`] в точках поля.
fn halo(step: usize) -> usize {
    (HALO * PER as f32 / step as f32).ceil() as usize
}

/// Какие слои поверх основы есть у точек поля и ближе [`HALO`]: по биту на слой.
fn laid(d: &Dents, area: Area) -> Vec<u8> {
    let pad = halo(area.step);
    let wide = area.padded(pad);
    let (side, picks) = (wide.w, wide.picks());
    let mut at = vec![0u8; side * wide.h];
    for (k, l) in d.over.iter().enumerate() {
        let Some(p) = wide.points(&l.power, false) else { continue };
        for (q, bits) in at.iter_mut().enumerate() {
            let first = wide.first(q);
            *bits |= (picks.iter().any(|o| p[first + o] > 0) as u8) << k;
        }
    }
    // Квадратом: вбок и вниз, каждый раз удваивая то, что уже собрано.
    for go in [1, side] {
        let mut len = 1;
        while len < 2 * pad + 1 {
            let more = len.min(2 * pad + 1 - len);
            for q in 0..at.len() - more * go {
                at[q] |= at[q + more * go];
            }
            len += more;
        }
    }
    (0..area.h).flat_map(|y| at[y * side..y * side + area.w].iter().copied()).collect()
}

/// Высота нетронутой земли у края ближайшей ямы. На ровном месте она и так известна, а дно
/// кратера на холме бывает выше луга, и яма ли это, видно только по краям. Точка — на `area.step`
/// точек маски.
fn brink(d: &Dents, area: Area) -> Vec<f32> {
    let around = brink_reach(area.step);
    let wide = area.padded(around);
    let at = |k: usize, from: isize, size: usize| ((from + k as isize) * area.step as isize + area.step as isize / 2).clamp(0, size as isize - 1);
    // Вес точки и её высота с этим весом: чем меньше тронута точка, тем он больше.
    let mut say = Vec::with_capacity(wide.w * wide.h);
    for y in 0..wide.h {
        let j = at(y, wide.y, d.rough.h);
        say.extend((0..wide.w).map(|x| {
            let i = at(x, wide.x, d.rough.w);
            let (h, dug) = d.layers().map(|l| l.lift(i, j)).fold((0.0, 0.0), |(h, dug), v| (h + v, dug - v.min(0.0)));
            let w = (0.02f32 + dug).powi(-3);
            [w, w * h]
        }));
    }
    // Ближние весят больше. По строкам, потом по столбцам — уже только нужным.
    let fade: Vec<f32> = (0..=2 * around).map(|k| (-(k.abs_diff(around) as f32 * area.step as f32 / PER as f32) / 0.22).exp()).collect();
    let sum = |near: &mut dyn Iterator<Item = [f32; 2]>| near.zip(&fade).fold([0.0; 2], |s, (v, f)| [s[0] + v[0] * f, s[1] + v[1] * f]);
    let rows: Vec<[f32; 2]> = say.chunks_exact(wide.w).flat_map(|row| row.windows(fade.len()).map(|near| sum(&mut near.iter().copied()))).collect();
    (0..area.w * area.h).map(|k| sum(&mut rows[k..].iter().step_by(area.w).copied())).map(|[w, h]| h / w).collect()
}

fn brink_reach(step: usize) -> usize {
    (AROUND * PER as f32 / step as f32).ceil() as usize
}

/// Чей вид у точек поля. Нетронутая земля у самой ямы — вида ближайшей тронутой точки: рваный
/// край и тень выходят за мазок.
pub(crate) fn owners(d: &Dents, m: &Mask, area: Area) -> Vec<u8> {
    let pad = halo(area.step);
    let wide = area.padded(pad);
    let none = || vec![0; area.w * area.h];
    let Some(whose) = wide.points(m, false) else { return none() };
    let mut touch = vec![0u8; whose.len()];
    for p in d.layers().map(|l| &l.power).chain([&d.rough, &d.worn]).filter_map(|m| wide.points(m, false)) {
        touch.iter_mut().zip(p).for_each(|(a, b)| *a = (*a).max(b));
    }
    // С каймой в точку: соседей у крайних точек проверять не надо.
    let (side, picks) = (wide.w + 2, wide.picks());
    let mut at = vec![(u16::MAX, 0u8); side * (wide.h + 2)];
    for q in 0..wide.w * wide.h {
        let first = wide.first(q);
        let mut most = 0;
        for o in &picks {
            if touch[first + o] > most {
                most = touch[first + o];
                at[(q / wide.w + 1) * side + q % wide.w + 1] = (0, whose[first + o]);
            }
        }
    }
    // Расстояние до ближайшей тронутой точки — двумя проходами, шаг 3, наискось 4.
    let near = [(1, 3), (side, 3), (side + 1, 4), (side - 1, 4)];
    let inner = || (1..=wide.h).flat_map(|y| (1..=wide.w).map(move |x| y * side + x));
    let mut step = |k: usize, back: bool| {
        for (o, far) in near {
            let from = at[if back { k + o } else { k - o }];
            let dist = from.0.saturating_add(far);
            if dist < at[k].0 {
                at[k] = (dist, from.1);
            }
        }
    };
    inner().for_each(|k| step(k, false));
    (1..=wide.h).rev().for_each(|y| (1..=wide.w).rev().for_each(|x| step(y * side + x, true)));
    let within = |(dist, whose): (u16, u8)| if dist as usize <= 3 * pad { whose } else { 0 };
    (0..area.h).flat_map(|y| (0..area.w).map(move |x| (y, x))).map(|(y, x)| within(at[(y + pad + 1) * side + x + pad + 1])).collect()
}

/// Прямоугольник карты, где рельеф виден в `view`: тронутые куски с запасом на тень, а если
/// неровная вся земля — весь вид.
pub fn seen(d: &Dents, view: [f32; 4], size: [f32; 2]) -> Option<[f32; 4]> {
    let v = [view[0].max(0.0), view[1].max(0.0), view[2].min(size[0]), view[3].min(size[1])];
    if v[0] >= v[2] || v[1] >= v[3] {
        return None;
    }
    if d.look.wave > 0.0 {
        return Some(v);
    }
    let (nx, ny) = d.rough.chunks_wh();
    let cl = |a: f32, n: usize| ((a / CHUNK_CELLS).floor().max(0.0) as usize).min(n - 1);
    let far = reach(d);
    let mut out: Option<[f32; 4]> = None;
    for cy in cl(v[1] - far, ny)..=cl(v[3] + far, ny) {
        for cx in cl(v[0] - far, nx)..=cl(v[2] + far, nx) {
            let c = cy * nx + cx;
            if d.layers().map(|l| &l.power).chain([&d.rough, &d.worn]).all(|m| m.chunk_gen(c) == Mask::EMPTY_GEN) {
                continue;
            }
            let (x, y) = (cx as f32 * CHUNK_CELLS, cy as f32 * CHUNK_CELLS);
            let r = [x - far, y - far, x + CHUNK_CELLS + far, y + CHUNK_CELLS + far];
            out = Some(out.map_or(r, |o| [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])]));
        }
    }
    let r = out?;
    let r = [r[0].max(v[0]), r[1].max(v[1]), r[2].min(v[2]), r[3].min(v[3])];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

/// Что показать: вид карты, свет и картинки голой земли.
pub struct Scene<'a> {
    pub dents: &'a Dents,
    /// Отпечаток пола, комнат и дорог: сменился — земля под рельефом пересчитывается.
    pub ground_key: u64,
    /// Земля куска карты: точка сетки масок в углу, точек по сторонам, шаг.
    pub ground: &'a dyn Fn([usize; 2], [usize; 2], usize) -> Ground,
    /// Точка карты в левом верхнем углу окна программы и точек egui на клетку.
    pub origin: [f32; 2],
    pub scale: f32,
    pub view: [f32; 4],
    /// К солнцу: единичный, ось вниз.
    pub sun: [f32; 2],
    /// Голая земля разных видов и которая из них у вида этажа и у каждого своего.
    pub soils: Vec<Soil>,
    pub slots: Vec<usize>,
    /// Налитое: по две строки на лужу — сперва первые строки всех, потом вторые (см. `LIQUID`).
    pub pools: Vec<[f32; 4]>,
    pub liquids: Vec<Liquid>,
    /// Стены над глубокими ямами ([`Dents::undermined`]), их отпечаток и сила их тени на дне.
    pub hung: &'a [(Segment, f32)],
    pub hung_key: u64,
    pub cast: f32,
}

/// Рисование мелкого рельефа: программы видеокарты общие, а кусок поля — свой у каждого
/// этажа, что виден (`slot`).
#[derive(Clone, Default)]
pub struct Painter {
    gpu: Arc<Mutex<Option<Gpu>>>,
    broken: Arc<AtomicBool>,
    /// Не собралась только вода.
    dry: Arc<AtomicBool>,
    /// Не собралась только пустота под стенами.
    bare: Arc<AtomicBool>,
    shown: Arc<AtomicUsize>,
    windows: HashMap<usize, (u64, Arc<Mutex<Window>>)>,
}

/// Через столько кадров без показа память видеокарты под этаж освобождается.
const REST: u64 = 240;

impl Painter {
    /// Шейдер не собрался (старый видеодрайвер): рельефа на карте не видно.
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    pub fn dry(&self) -> bool {
        self.dry.load(Ordering::Relaxed)
    }

    pub fn bare(&self) -> bool {
        self.bare.load(Ordering::Relaxed)
    }

    pub fn shown(&self) -> usize {
        self.shown.load(Ordering::Relaxed)
    }

    /// Отпустить этажи, которых давно не видно: у каждого в памяти видеокарты своё поле.
    pub fn sweep(&mut self, painter: &egui::Painter) {
        let now = painter.ctx().cumulative_frame_nr();
        let (old, left) = std::mem::take(&mut self.windows).into_iter().partition::<HashMap<_, _>, _>(|(_, w)| w.0 + REST < now);
        self.windows = left;
        if old.is_empty() {
            return;
        }
        let callback = egui_glow::CallbackFn::new(move |_, gl_painter| old.values().filter_map(|w| w.1.lock().ok()).for_each(|mut w| unsafe { w.free(gl_painter.gl()) }));
        painter.add(egui::PaintCallback { rect: painter.clip_rect(), callback: Arc::new(callback) });
    }

    pub fn paint(&mut self, painter: &egui::Painter, slot: usize, scene: Scene) {
        let d = scene.dents;
        let size = [d.rough.w as f32 / PER as f32, d.rough.h as f32 / PER as f32];
        let Some(rect) = seen(d, scene.view, size) else { return };
        if self.broken() {
            return;
        }
        let seen = self.windows.entry(slot).or_default();
        seen.0 = painter.ctx().cumulative_frame_nr();
        let window = seen.1.clone();
        if let Ok(mut w) = window.lock() {
            w.follow(d, &scene, rect);
        }
        let all: Vec<Look> = std::iter::once(&d.look).chain(d.styles.iter().map(|s| &s.look)).map(|l| l.clamped()).collect();
        let slot = |k: usize| scene.slots.get(k).copied().unwrap_or(0) as f32;
        let looks = all.iter().map(|l| [l.slope, l.rag, l.bare, l.stones]).chain(all.iter().enumerate().map(|(k, l)| [l.lip, l.shade, slot(k), 0.0])).collect();
        let frame = Frame { looks, wave: all[0].wave, layers: d.over.len(), tall: d.tall(), range: range(d), reach: reach(d), origin: scene.origin, scale: scene.scale, rect, sun: scene.sun, soils: scene.soils, pools: scene.pools, liquids: scene.liquids, cast: scene.cast };
        let (gpu, broken, dry, bare, shown) = (self.gpu.clone(), self.broken.clone(), self.dry.clone(), self.bare.clone(), self.shown.clone());
        let callback = egui_glow::CallbackFn::new(move |info, gl_painter| {
            let gl = gl_painter.gl();
            let (Ok(mut gpu), Ok(mut win)) = (gpu.lock(), window.lock()) else { return };
            let fail = |e: String| {
                eprintln!("мелкий рельеф не рисуется: {e}");
                broken.store(true, Ordering::Relaxed);
            };
            if gpu.is_none() {
                match unsafe { Gpu::new(gl) } {
                    Ok(g) => *gpu = Some(g),
                    Err(e) => return fail(e),
                }
            }
            if let Err(e) = unsafe { win.upload(gl) } {
                return fail(e);
            }
            let soils: Option<Vec<_>> = frame.soils.iter().map(|s| Some([gl_painter.texture(s.soil.0)?, gl_painter.texture(s.frost.0)?])).collect();
            let liquids: Option<Vec<_>> = frame.liquids.iter().map(|l| gl_painter.texture(l.picture.0)).collect();
            let (Some(g), Some(soils), Some(liquids)) = (gpu.as_mut(), soils, liquids) else { return };
            if g.liquid.is_none() && !liquids.is_empty() && !dry.load(Ordering::Relaxed) {
                match unsafe { program(gl, LIQUID) } {
                    Ok(p) => g.liquid = Some(p),
                    // Сами ямы видны и без воды в них.
                    Err(e) => {
                        eprintln!("вода в ямах не рисуется: {e}");
                        dry.store(true, Ordering::Relaxed);
                    }
                }
            }
            if g.hollow.is_none() && win.hung_rect.is_some() && !bare.load(Ordering::Relaxed) {
                match unsafe { program(gl, &HOLLOW.replace("FOOTING", &format!("{:.3}", crate::dents::FOOTING))) } {
                    Ok(p) => g.hollow = Some(p),
                    // Без неё яма просто проходит под стеной.
                    Err(e) => {
                        eprintln!("пустота под стенами не рисуется: {e}");
                        bare.store(true, Ordering::Relaxed);
                    }
                }
            }
            unsafe { g.draw(gl, &mut win, &frame, &info, gl_painter.intermediate_fbo(), &soils, &liquids) };
            shown.fetch_add(1, Ordering::Relaxed);
        });
        painter.add(egui::PaintCallback { rect: painter.clip_rect(), callback: Arc::new(callback) });
    }
}

impl Window {
    /// Перевести окно на кусок карты `rect` и собрать то, что в нём поменялось.
    fn follow(&mut self, d: &Dents, scene: &Scene, rect: [f32; 4]) {
        let (nx, ny) = d.rough.chunks_wh();
        let far = reach(d) + 0.5;
        let cl = |a: f32, n: usize| ((a / CHUNK_CELLS).floor().max(0.0) as usize).min(n - 1);
        let (cx0, cx1) = (cl(rect[0] - far, nx), cl(rect[2] + far, nx));
        let (cy0, cy1) = (cl(rect[1] - far, ny), cl(rect[3] + far, ny));
        let (w, h) = (cx1 - cx0 + 1, cy1 - cy0 + 1);
        // Точек поля — не больше, чем точек экрана и чем влезет в текстуру.
        let mut step = if scene.scale < 6.0 { 2 } else { 1 };
        while step < CHUNK && w.max(h) * CHUNK / step > FIELD_MAX {
            step *= 2;
        }
        let at = [cx0, cy0, w, h, step];
        let sub = CHUNK / step;
        let need = d.over.len().div_ceil(2);
        // Не показанное копится: проще собрать всё заново, чем догонять.
        let heavy = self.pending.iter().map(|p| p.size[0] * p.size[1]).sum::<usize>() > 8 * w * h * sub * sub;
        if self.at != at || self.was.get(&0).is_some_and(|m| (m.w, m.h) != (d.rough.w, d.rough.h)) || heavy {
            self.at = at;
            self.sheets = 0;
            self.size = [w * sub, h * sub];
            self.was.clear();
            self.pending.clear();
            self.fresh = true;
            self.land_key = 0;
            self.hung_key = 0;
        }
        if self.sheets < need {
            self.sheets = crate::dents::LAYERS.div_ceil(2);
            self.fresh_sheets = true;
        }
        let news = self.news(d, [nx, ny]);
        self.pending.extend(news);
        let key = scene.ground_key | 1;
        if self.land_key != key {
            self.land_key = key;
            let n = (CHUNK / crate::dents::FINE / step).max(1);
            self.land = Some((scene.ground)([cx0 * CHUNK / crate::dents::FINE, cy0 * CHUNK / crate::dents::FINE], [w * n, h * n], CHUNK / crate::dents::FINE / n));
        }
        let key = scene.hung_key | 1;
        if self.hung_key != key {
            self.hung_key = key;
            let corner = [cx0 as f32 * CHUNK_CELLS, cy0 as f32 * CHUNK_CELLS];
            let span = [w as f32 * CHUNK_CELLS, h as f32 * CHUNK_CELLS];
            let near = |s: &(Segment, f32)| {
                let far = s.1 + BESIDE;
                (0..2).all(|k| s.0.0[k].max(s.0.1[k]) + far > corner[k] && s.0.0[k].min(s.0.1[k]) - far < corner[k] + span[k])
            };
            let walls: Vec<(Segment, f32)> = scene.hung.iter().copied().filter(near).collect();
            self.hung_rect = walls.iter().map(|&((a, b), half)| [a[0].min(b[0]) - half - BESIDE, a[1].min(b[1]) - half - BESIDE, a[0].max(b[0]) + half + BESIDE, a[1].max(b[1]) + half + BESIDE]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
            self.hung = self.hung_rect.map(|_| {
                let per = HUNG_PER.min((PER / step).max(1));
                let size = [w, h].map(|n| n * CHUNK / PER * per);
                (size, beside(&walls, corner, size, per as f32))
            });
        }
    }
}

impl Window {
    /// Стороны текстуры с землёй у края ям.
    fn brink(&self) -> [usize; 2] {
        self.size.map(|n| n * self.at[4] / BRINK.max(self.at[4]))
    }

    /// Что поменялось в масках с прошлого раза — новыми прямоугольниками текстур.
    fn news(&mut self, d: &Dents, [nx, ny]: [usize; 2]) -> Vec<Patch> {
        let [cx0, cy0, w, h, step] = self.at;
        let now: HashMap<usize, &Mask> = d.masks().chain(d.pools.iter().enumerate().map(|(k, p)| (POOLS + k, &p.shore))).collect();
        let mut keys: Vec<usize> = now.keys().chain(self.was.keys()).copied().collect();
        keys.sort_unstable();
        keys.dedup();
        keys.retain(|k| match (now.get(k), self.was.get(k)) {
            (Some(a), Some(b)) => a.stamp() != b.stamp(),
            _ => true,
        });
        if keys.is_empty() {
            return Vec::new();
        }
        let blank = d.rough.blank_like();
        let halo = halo(step);
        let mut out = Vec::new();
        let coarse = BRINK.max(step);
        // Точки поля (каждая — `step` точек маски) под прямоугольником масок с запасом `pad`.
        let area = |r: Option<[usize; 4]>, pad: usize, step: usize| -> Option<Area> {
            let r = r?;
            let size = [d.rough.w, d.rough.h];
            let side = |k: usize, c0: usize, n: usize| {
                let (lo, hi) = (c0 * CHUNK / step, (c0 + n) * CHUNK / step);
                let a = (r[k] / step).saturating_sub(pad).max(lo);
                // Крайняя точка карты продолжается до конца поля.
                let b = if r[k + 2] + pad * step >= size[k] { hi } else { (r[k + 2].div_ceil(step) + pad).min(hi) };
                (a < b).then(|| (a, b - a))
            };
            let ((x, w), (y, h)) = (side(0, cx0, w)?, side(1, cy0, h)?);
            Some(Area { x: x as isize, y: y as isize, w, h, step })
        };
        let mut dented: Option<[usize; 4]> = None;
        // Соседние куски — тоже: запас вокруг мазка заходит из них, а края впадины бывают и дальше.
        let far = (brink_reach(coarse) * coarse).div_ceil(CHUNK);
        for (cy, cx) in (cy0.saturating_sub(far)..(cy0 + h + far).min(ny)).flat_map(|cy| (cx0.saturating_sub(far)..(cx0 + w + far).min(nx)).map(move |cx| (cy, cx))) {
            let (mut field, mut marks, mut sheets) = (None, None, [None; 4]);
            for &key in &keys {
                let m = now.get(&key).copied().unwrap_or(&blank);
                let Some(r) = m.changed(self.was.get(&key), cy * nx + cx) else { continue };
                let grow = |to: &mut Option<[usize; 4]>| *to = Some(to.map_or(r, |o: [usize; 4]| [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])]));
                match key {
                    0 | 1 => grow(&mut field),
                    2 => {}
                    _ if key >= POOLS => {
                        grow(&mut marks);
                        continue;
                    }
                    _ if key < 8 => grow(&mut field),
                    _ => grow(&mut sheets[(key - 8) / 8]),
                }
                // Чей вид — по всему, что тронуто; какие слои — по силе слоёв.
                if key >= 4 {
                    grow(&mut dented);
                }
                if key == 2 || (d.whose.is_some() && (key < 2 || key % 4 == 0)) || (key >= 8 && key % 4 == 0) {
                    grow(&mut marks);
                }
            }
            let area = |r: Option<[usize; 4]>, pad: usize| area(r, pad, step);
            let mut put = |a: Area, what: What| out.push(Patch { at: [a.x as usize - cx0 * CHUNK / step, a.y as usize - cy0 * CHUNK / step], size: [a.w, a.h], what });
            if let Some(a) = area(field, 1) {
                put(a, What::Field(weave(coat(&d.base, a), [thin(&d.rough, a, part), thin(&d.worn, a, part)])));
            }
            for (k, r) in sheets.into_iter().enumerate() {
                if let Some(a) = area(r, 1) {
                    let layer = |n: usize| d.over.get(n).map_or_else(|| [vec![0.0; a.w * a.h], vec![0.0; a.w * a.h]], |l| coat(l, a));
                    put(a, What::Sheet(k, weave(layer(2 * k), layer(2 * k + 1))));
                }
            }
            if let Some(a) = area(marks, halo) {
                let whose = d.whose.as_ref().map_or_else(|| vec![0; a.w * a.h], |m| owners(d, m, a));
                put(a, What::Marks(whose.into_iter().zip(laid(d, a)).zip(pooled(d, a)).flat_map(|((a, b), [c, d])| [a, b, c, d]).collect()));
            }
        }
        if let Some(a) = area(dented, brink_reach(coarse), coarse) {
            out.push(Patch { at: [a.x as usize - cx0 * CHUNK / coarse, a.y as usize - cy0 * CHUNK / coarse], size: [a.w, a.h], what: What::Brink(brink(d, a)) });
        }
        for key in keys {
            match now.get(&key) {
                Some(m) => self.was.insert(key, (*m).clone()),
                None => self.was.remove(&key),
            };
        }
        out
    }
}

/// К солнцу по направлению теней карты (градусы по часовой от «вправо»).
pub fn sun(shadow_angle: f32) -> [f32; 2] {
    let (s, c) = shadow_angle.to_radians().sin_cos();
    [-c, -s]
}

/// Преобладающий вид земли карты: под неё и подбирается картинка голой земли.
pub fn main_material(map: &crate::map::Map) -> Option<usize> {
    let mut areas: HashMap<usize, f32> = HashMap::new();
    for c in map.terrain.iter().chain(&map.room_floor) {
        let grassy = map.materials.get(c.material as usize).and_then(crate::dents::kind).is_some_and(|k| !matches!(k.0, Kind::Dirt | Kind::Sand));
        if grassy {
            *areas.entry(c.material as usize).or_default() += c.mask.area();
        }
    }
    areas.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|a| a.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dents::{Brush, Dig, Stroke};

    /// Кусок `cx, cy` поля целиком.
    fn chunk(cx: usize, cy: usize, step: usize) -> Area {
        let sub = CHUNK / step;
        Area { x: (cx * sub) as isize, y: (cy * sub) as isize, w: sub, h: sub, step }
    }

    /// Окно, где видна вся карта; `scale` — точек экрана на клетку.
    fn follow(w: &mut Window, d: &Dents, scale: f32) {
        follow_in(w, d, scale, [0.0, 0.0, (d.rough.w / PER) as f32, (d.rough.h / PER) as f32]);
    }

    fn follow_in(w: &mut Window, d: &Dents, scale: f32, view: [f32; 4]) {
        let ground = |_: [usize; 2], [w, h]: [usize; 2], _: usize| Ground { w, h, land: vec![255; w * h * 4], kinds: vec![0; w * h * 4] };
        let id = egui::TextureId::default();
        let soil = Soil { soil: (id, [1.0; 2]), frost: (id, [1.0; 2]), own: false };
        w.follow(d, &Scene { dents: d, ground_key: 7, ground: &ground, origin: [0.0; 2], scale, view, sun: [0.0, 1.0], soils: vec![soil], slots: vec![0], pools: Vec::new(), liquids: Vec::new(), hung: &[], hung_key: 0, cast: 0.0 }, view);
    }

    /// Текстуры, какими они стали бы у видеокарты.
    #[derive(Default)]
    struct Shown {
        field: Vec<f32>,
        marks: Vec<u8>,
        brink: Vec<f32>,
        sheets: Vec<Vec<f32>>,
    }

    impl Shown {
        fn take(&mut self, w: &mut Window) {
            let [side, tall] = w.size;
            if std::mem::take(&mut w.fresh) {
                *self = Self { field: vec![0.0; side * tall * 4], marks: vec![0; side * tall * 4], brink: vec![0.0; w.brink().iter().product()], sheets: Vec::new() };
            }
            if std::mem::take(&mut w.fresh_sheets) {
                assert!(self.sheets.is_empty(), "листы заводятся один раз");
                self.sheets = vec![vec![0.0; side * tall * 4]; w.sheets];
            }
            fn lay<T: Copy>(to: &mut [T], from: &[T], side: usize, p: &Patch) {
                let per = from.len() / (p.size[0] * p.size[1]);
                for (k, row) in from.chunks_exact(p.size[0] * per).enumerate() {
                    let at = ((p.at[1] + k) * side + p.at[0]) * per;
                    to[at..at + row.len()].copy_from_slice(row);
                }
            }
            for p in std::mem::take(&mut w.pending) {
                match &p.what {
                    What::Field(v) => lay(&mut self.field, v, side, &p),
                    What::Marks(v) => lay(&mut self.marks, v, side, &p),
                    What::Brink(v) => lay(&mut self.brink, v, w.brink()[0], &p),
                    What::Sheet(k, v) => lay(&mut self.sheets[*k], v, side, &p),
                }
            }
        }
    }

    #[test]
    fn how_far_a_hanging_wall_is() {
        let walls = [(([2.0, 2.0], [4.0, 2.0]), 0.25), (([3.0, 2.0], [3.0, 4.0]), 0.25)];
        let at = [1.0, 0.0];
        let v = beside(&walls, at, [48, 64], 8.0);
        let of = |x: f32, y: f32| v[((y - at[1]) * 8.0) as usize * 48 + ((x - at[0]) * 8.0) as usize];
        assert!((of(2.5, 2.0) + 0.25).abs() < 0.08, "середина стены: {}", of(2.5, 2.0));
        assert!((of(2.5, 1.0) - 0.75).abs() < 0.08, "клетка от оси: {}", of(2.5, 1.0));
        assert!((of(4.0, 3.5) - 0.75).abs() < 0.08, "ближе вторая: {}", of(4.0, 3.5));
        assert_eq!(of(6.9, 7.9), BESIDE, "далеко");
    }

    #[test]
    fn updating_a_spot_gives_the_same_as_building_anew() {
        let own = crate::dents::Style::new(crate::dents::PRESETS[3].1, String::new());
        let brush = |dig, size, depth, add| Brush { dig, size, depth, add };
        let strokes = [
            (brush(Dig::Pit, 3.0, 1.5, true), None, [[2.0, 3.0], [34.4, 15.0]]),
            (brush(Dig::Pit, 2.0, 1.5, true), Some(&own), [[8.0, 1.0], [7.5, 20.6]]),
            (brush(Dig::Hump, 5.0, 3.0, true), None, [[34.9, 0.1], [9.0, 20.9]]),
            (brush(Dig::Pit, 2.5, 9.0, true), None, [[0.0, 7.0], [32.0, 14.0]]),
            (brush(Dig::Ruts, 1.5, 1.0, false), None, [[1.0, 19.0], [34.0, 2.0]]),
            (brush(Dig::Rough, 3.0, 1.0, false), Some(&own), [[25.0, 1.0], [25.5, 17.0]]),
            (brush(Dig::Pit, 1.0, 2.0, false), None, [[16.0, 8.0], [24.0, 12.0]]),
            (brush(Dig::Level, 4.0, 1.0, false), None, [[7.9, 8.1], [34.9, 20.9]]),
        ];
        // Издалека поле берётся через точку. Размеры карты не кратны куску, а видна она то вся,
        // то краем: мазки идут и за окном.
        let views = [[0.0, 0.0, 35.0, 21.0], [0.0, 0.0, 3.0, 3.0], [33.0, 19.0, 35.0, 21.0], [20.0, 0.0, 21.0, 21.0]];
        for (scale, view) in [40.0, 4.0].into_iter().flat_map(|s| views.map(|v| (s, v))) {
            let mut d = Dents::for_cells(35, 21, Look::default(), String::new());
            let (mut w, mut shown) = (Window::default(), Shown::default());
            let mut hollow = false;
            let mut same = |d: &Dents, what: &str| {
                follow_in(&mut w, d, scale, view);
                let spots = w.pending.iter().map(|p| p.size[0] * p.size[1]).max().unwrap_or(0);
                shown.take(&mut w);
                let (mut anew, mut all) = (Window::default(), Shown::default());
                follow_in(&mut anew, d, scale, view);
                all.take(&mut anew);
                assert!(shown.field == all.field, "{what}: поле, масштаб {scale}, видно {view:?}");
                assert!(shown.brink == all.brink, "{what}: земля у края, масштаб {scale}, видно {view:?}");
                hollow |= shown.brink.iter().any(|&v| v > 0.3);
                assert!(shown.marks == all.marks, "{what}: виды и слои, масштаб {scale}, видно {view:?}");
                all.sheets.resize(shown.sheets.len(), vec![0.0; shown.field.len()]);
                assert!(shown.sheets == all.sheets, "{what}: слои, масштаб {scale}, видно {view:?}");
                spots
            };
            let mut before = vec![d.clone()];
            for (k, (brush, own, [a, b])) in strokes.into_iter().enumerate() {
                let mut s = Stroke::begin(&mut d, brush, own, a);
                for t in 1..=6 {
                    let t = t as f32 / 6.0;
                    s.to(&mut d, [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                    same(&d, &format!("мазок {k}, {t:.2}"));
                }
                s.end(&mut d);
                same(&d, &format!("мазок {k} окончен"));
                before.push(d.clone());
            }
            assert!(d.over.len() >= 3, "слоёв {}", d.over.len());
            for (k, d) in before.iter().enumerate().rev() {
                same(d, &format!("отмена до {k}"));
            }
            // Точка в углу не пересобирает ни карту, ни кусок.
            if view[0] > 0.0 {
                continue;
            }
            let mut e = before[8].clone();
            e.draw(Brush { dig: Dig::Pit, size: 0.5, depth: 1.0, add: true }, None, &[[1.0, 1.0]]);
            same(&before[8], "снова конец");
            assert!((1..CHUNK * CHUNK / 4).contains(&same(&e, "точка")));
            assert!(hollow || view[2] < 35.0, "кочки у ям есть");
        }
    }

    #[test]
    fn a_pit_is_measured_from_the_ground_around_it() {
        let brush = |dig, size, depth| Brush { dig, size, depth, add: true };
        // Высота точки и насколько она ниже земли у края ямы.
        let seen = |strokes: &[(Brush, [f32; 2])], at: [f32; 2]| {
            let mut d = Dents::for_cells(30, 20, Look::default(), String::new());
            strokes.iter().for_each(|(b, p)| d.draw(*b, None, &[*p]));
            let all = brink(&d, Area { x: 0, y: 0, w: 30 * PER / BRINK, h: 20 * PER / BRINK, step: BRINK });
            let h: f32 = d.layers().map(|l| l.lift((at[0] * PER as f32) as isize, (at[1] * PER as f32) as isize)).sum();
            (h, all[(at[1] * 4.0) as usize * 30 * PER / BRINK + (at[0] * 4.0) as usize] - h)
        };
        let hill = [(brush(Dig::Hump, 5.0, 5.0), [15.0, 10.0]), (brush(Dig::Hump, 5.0, 5.0), [15.0, 10.0])];
        let c = [15.0, 10.0];
        assert!(seen(&hill, c).1 < 0.1, "холм без ямы — не яма");
        let crater = [&hill[..], &[(brush(Dig::Pit, 1.6, 4.0), c)]].concat();
        let (h, low) = seen(&crater, c);
        assert!(h > 0.5 && low > 0.5, "кратер — яма, хотя дно его выше луга: {h}, {low}");
        assert!(seen(&crater, [5.0, 10.0]).1.abs() < 0.01);
        let filled = [(brush(Dig::Pit, 3.0, 5.0), c), (brush(Dig::Hump, 3.0, 5.0), c)];
        assert!(seen(&filled, c).1 < 0.05, "засыпанная яма — уже не яма");
        // Бугор в яме вровень с лугом — не яма, хоть рядом и высокий холм.
        let beside = [(brush(Dig::Pit, 4.0, 5.0), c), (brush(Dig::Hump, 2.0, 5.0), c), (brush(Dig::Hump, 5.0, 9.0), [15.0, 4.2])];
        assert!(seen(&beside, c).1 < 0.12, "бугор у холма: {:?}", seen(&beside, c));
    }

    #[test]
    fn only_the_touched_part_of_the_view_is_drawn() {
        let mut d = Dents::for_cells(64, 64, Look::default(), String::new());
        assert_eq!(seen(&d, [0.0, 0.0, 64.0, 64.0], [64.0, 64.0]), None);
        d.draw(Brush { dig: Dig::Pit, size: 1.0, depth: 1.0, add: false }, None, &[[20.0, 20.0]]);
        let r = seen(&d, [0.0, 0.0, 64.0, 64.0], [64.0, 64.0]).unwrap();
        assert!(r[0] <= 18.0 && r[2] >= 22.0 && r[2] - r[0] < 20.0, "{r:?}");
        assert_eq!(seen(&d, [40.0, 40.0, 60.0, 60.0], [64.0, 64.0]), None, "в виде без ям рисовать нечего");
        d.look.wave = 0.2;
        assert_eq!(seen(&d, [-5.0, 0.0, 80.0, 30.0], [64.0, 64.0]), Some([0.0, 0.0, 64.0, 30.0]));
    }

    #[test]
    fn a_window_refreshes_only_what_changed() {
        let mut d = Dents::for_cells(64, 64, Look::default(), String::new());
        d.draw(Brush { dig: Dig::Pit, size: 1.0, depth: 1.0, add: false }, None, &[[20.0, 20.0], [50.0, 20.0]]);
        let mut w = Window::default();
        let go = |w: &mut Window, d: &Dents| follow(w, d, 40.0);
        go(&mut w, &d);
        assert!(w.fresh && w.land.is_some() && !w.pending.is_empty());
        (w.fresh, w.land) = (false, None);
        w.pending.clear();
        go(&mut w, &d);
        assert!(w.pending.is_empty() && w.land.is_none(), "ничего не менялось");
        let mut e = d.clone();
        e.draw(Brush { dig: Dig::Pit, size: 1.0, depth: 1.0, add: false }, None, &[[4.0, 60.0]]);
        go(&mut w, &e);
        assert!((1..=4).contains(&w.pending.len()), "{}", w.pending.len());
        assert!(w.pending.iter().all(|p| p.size[0].max(p.size[1]) < 3 * PER), "только само пятно");
        // Отмена возвращает прежнее — и пустое тоже.
        w.pending.clear();
        go(&mut w, &d);
        assert!(w.pending.iter().any(|p| matches!(&p.what, What::Field(v) if v.iter().all(|&v| v == 0.0))));
    }

    #[test]
    fn the_ground_next_to_a_pit_takes_its_look_across_chunks() {
        let own = crate::dents::Style::new(crate::dents::PRESETS[3].1, String::new());
        let mut d = Dents::for_cells(24, 8, Look::default(), String::new());
        // Яма у самой границы кусков (8 клеток): её край и запас вокруг — уже в соседнем.
        d.draw(Brush { dig: Dig::Pit, size: 1.0, depth: 1.0, add: false }, Some(&own), &[[6.95, 4.0]]);
        let m = d.whose.clone().unwrap();
        let two = [owners(&d, &m, chunk(0, 0, 1)), owners(&d, &m, chunk(1, 0, 1))];
        let whose = |i: usize, j: usize| two[i / CHUNK][j * CHUNK + i % CHUNK];
        let all = || (0..CHUNK).flat_map(|j| (0..2 * CHUNK).map(move |i| (i, j)));
        let dug: Vec<(usize, usize)> = all().filter(|&(i, j)| d.touch(i as isize, j as isize) > 0).collect();
        let mut over = 0;
        for (i, j) in all() {
            let (far, from) = dug.iter().map(|&(x, y)| ((x as f32 - i as f32).hypot(y as f32 - j as f32), x)).fold((f32::MAX, 0), |a, b| if b.0 < a.0 { b } else { a });
            // Расстояние считается шагами по сетке и чуть отличается от прямого.
            assert!(if far < 7.0 { whose(i, j) == 1 } else { far < 9.0 || whose(i, j) == 0 }, "{i}, {j}: до ямы {far} точек");
            over += (i >= CHUNK && from < CHUNK && whose(i, j) == 1) as usize;
        }
        assert!(over > 0, "запас от ямы одного куска виден в другом");
        assert!(owners(&d, &m, chunk(0, 0, 4)).contains(&1), "и издалека вид тот же");
    }

    #[test]
    fn a_layer_is_marked_with_a_margin_across_chunks_and_goes_to_its_sheet() {
        let mut d = Dents::for_cells(24, 8, Look::default(), String::new());
        let pit = |size| Brush { dig: Dig::Pit, size, depth: 1.0, add: true };
        d.draw(pit(3.0), None, &[[6.0, 4.0]]);
        d.draw(pit(1.0), None, &[[6.95, 4.0]]);
        assert_eq!(d.over.len(), 1);
        for step in [1, 4] {
            let sub = CHUNK / step;
            let two = [laid(&d, chunk(0, 0, step)), laid(&d, chunk(1, 0, step))];
            let margin = (HALO * PER as f32) as isize;
            for (i, j) in (0..CHUNK).step_by(step).flat_map(|j| (0..2 * CHUNK).step_by(step).map(move |i| (i, j))) {
                let marked = two[i / CHUNK][j / step * sub + i % CHUNK / step] == 1;
                let near = (-margin..=margin).step_by(2).any(|y| (-margin..=margin).step_by(2).any(|x| d.over[0].power.get(i as isize + x, j as isize + y) > 0));
                assert!(marked || !near, "шаг {step}: {i}, {j} — рядом со слоем, а не отмечено");
            }
            assert!(two[1].contains(&1) && two[1].contains(&0));
        }
        let (mut w, mut shown) = (Window::default(), Shown::default());
        follow(&mut w, &d, 40.0);
        shown.take(&mut w);
        let k = (4 * PER * w.size[0] + 6 * PER + 12) * 4;
        assert!(shown.sheets.len() == 4 && shown.sheets[0][k] > 0.5 && shown.sheets[0][k + 1] < -0.1 && shown.sheets[0][k + 2] == 0.0);
    }

    #[test]
    fn a_huge_map_from_afar_still_fits_a_texture() {
        let mut d = Dents::for_cells(700, 300, Look { wave: 0.3, ..Look::default() }, String::new());
        d.draw(Brush { dig: Dig::Pit, size: 5.0, depth: 5.0, add: false }, None, &[[350.0, 150.0], [360.0, 150.0]]);
        let mut w = Window::default();
        follow(&mut w, &d, 2.0);
        assert!(w.size.iter().all(|&s| s <= FIELD_MAX) && w.at[4] >= 4, "{:?} {:?}", w.size, w.at);
        let mut shown = Shown::default();
        shown.take(&mut w);
        let deepest = shown.field.chunks(4).map(|v| v[1] * v[0]).fold(0.0, f32::min);
        assert!(deepest < -0.5, "яма видна и издалека: {deepest}");
    }

    #[test]
    fn the_sun_stands_opposite_to_the_shadows() {
        let s = sun(45.0);
        assert!(s[0] < -0.7 && s[1] < -0.7, "тень вправо-вниз — солнце слева сверху");
    }
}
