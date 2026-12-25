//! Пол по рисунку пола под ним: мох, снег и грязь сперва забиваются в швы между камнями и
//! лишь потом, где их много, накрывают сами камни. Обычный мягкий край кладёт второй пол
//! полупрозрачным пятном поверх кладки — оно выглядит краской, а не мхом.
//!
//! У каждого пола есть высота (`library::height_image`): картинка, где шов — 0, самый верх
//! камня — 1, а промежуточного поровну. Поэтому доля слоя в точке прямо говорит, какую часть
//! нижнего рисунка он закрыл: при трети видны одни швы. Издали швов не разглядеть, и слой
//! переходит в обычную полупрозрачность той же силы — тон карты от масштаба не меняется.
//!
//! Рисуется своей программой, как край в [`crate::blend`]; попадает и в выгрузку.

use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Сколько нижних полов слой различает в одном месте; прочие для него ровные.
pub const UNDER: usize = 4;

/// Точек экрана на клетку, мельче которых швов уже не разглядеть; с [`NEAR`] видно всё.
pub const FAR: f32 = 9.0;
const NEAR: f32 = 26.0;

/// Вершина слоя. `at` — место на карте, клетки: от него и узор нижних полов, и рваность края.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub at: [f32; 2],
    /// Доля слоя в точке, 0–1.
    pub share: f32,
    /// Чей пол под ним и в каких долях ([`UNDER`]); остаток до 255 — ровное, без рисунка.
    pub under: [u8; UNDER],
}

/// Пол под слоем: картинка его высоты и как точка карты попадает в его плитку.
#[derive(Clone, Copy)]
pub struct Under {
    pub height: egui::TextureId,
    /// Строки поворота и размера плитки: `u = x·m0 + y·m1`, `v = x·m2 + y·m3`.
    pub turn: [f32; 4],
}

pub struct Sheet {
    pub texture: egui::TextureId,
    pub under: Vec<Under>,
    /// Сперва на высокое, а не в швы.
    pub high: bool,
    /// Точек экрана на клетку.
    pub scale: f32,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

const VERTEX: &str = r#"
uniform vec2 u_screen;
uniform vec2 u_origin;
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_tc;
layout(location = 2) in vec2 a_at;
layout(location = 3) in float a_share;
layout(location = 4) in vec4 a_under;
out vec2 v_tc;
out vec2 v_at;
out float v_share;
out vec4 v_under;
void main() {
    vec2 p = (a_pos - u_origin) / u_screen;
    gl_Position = vec4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    v_tc = a_tc;
    v_at = a_at;
    v_share = a_share;
    v_under = a_under;
}
"#;

const FRAGMENT: &str = r#"
uniform sampler2D u_tex;
uniform sampler2D u_h0;
uniform sampler2D u_h1;
uniform sampler2D u_h2;
uniform sampler2D u_h3;
uniform vec4 u_turn[4];
uniform float u_high;
uniform vec3 u_scale;
in vec2 v_tc;
in vec2 v_at;
in float v_share;
in vec4 v_under;
out vec4 f_color;

// Полуширина перехода «закрыто — открыто» по высоте.
const float SOFT = 0.13;

float hash(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y) - 0.5;
}
vec2 tile(vec4 m) { return vec2(dot(v_at, m.xy), dot(v_at, m.zw)); }

void main() {
    vec4 c = texture(u_tex, v_tc);
    float a = clamp(v_share, 0.0, 1.0);
    float drawn = clamp(dot(v_under, vec4(1.0)), 0.0, 1.0);
    float h = 0.5 * (1.0 - drawn)
        + v_under.x * texture(u_h0, tile(u_turn[0])).r
        + v_under.y * texture(u_h1, tile(u_turn[1])).r
        + v_under.z * texture(u_h2, tile(u_turn[2])).r
        + v_under.w * texture(u_h3, tile(u_turn[3])).r;
    h = mix(h, 1.0 - h, u_high);
    // Клочьями: где гуще, где жиже. У нуля и у сплошного — без рваности.
    float n = noise(v_at / 1.7) * 0.5 + noise(v_at * 2.0 + 17.3) * 0.36;
    float t = clamp(a + n * 4.0 * a * (1.0 - a) * drawn, 0.0, 1.0);
    // Порог идёт от −SOFT до 1 + SOFT: ноль не закрывает ничего, единица — всё.
    float e = t * (1.0 + 2.0 * SOFT) - SOFT;
    float k = smoothstep(h - SOFT, h + SOFT, e);
    // Слой лежит поверх камня: вдоль его края — тонкая тень.
    float wide = smoothstep(h - SOFT - 0.1, h + SOFT - 0.1, e);
    float near = smoothstep(u_scale.y, u_scale.z, u_scale.x) * drawn;
    k = mix(t, k, near);
    // Нет слоя — нет и тени от него.
    float shade = max(wide - k, 0.0) * 0.5 * near * smoothstep(0.0, 0.05, a);
    // Просвечивающая плитка (у FA прозрачность — высота) в швах — как на тёмной земле, а не
    // стеклом; к сплошному слою сходит к обычному виду.
    float cover = mix(1.0, c.a, smoothstep(0.6, 1.0, a));
    vec3 rgb = c.rgb + max(cover - c.a, 0.0) * 0.15;
    float alpha = cover * k;
    f_color = vec4(rgb * k, alpha + shade * (1.0 - alpha));
}
"#;

struct Gpu {
    program: glow::Program,
    vao: glow::VertexArray,
    vertices: glow::Buffer,
    indices: glow::Buffer,
    screen: Option<glow::UniformLocation>,
    origin: Option<glow::UniformLocation>,
    turn: Option<glow::UniformLocation>,
    high: Option<glow::UniformLocation>,
    scale: Option<glow::UniformLocation>,
}

impl Gpu {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let (vs, fs) = (crate::blend::shader(gl, glow::VERTEX_SHADER, VERTEX)?, crate::blend::shader(gl, glow::FRAGMENT_SHADER, FRAGMENT)?);
            let program = gl.create_program()?;
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.link_program(program);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let (vao, vertices, indices) = (gl.create_vertex_array()?, gl.create_buffer()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let stride = size_of::<Vertex>() as i32;
            let mut at = 0;
            for (k, n) in [2, 2, 2, 1].into_iter().enumerate() {
                gl.enable_vertex_attrib_array(k as u32);
                gl.vertex_attrib_pointer_f32(k as u32, n, glow::FLOAT, false, stride, at);
                at += n * 4;
            }
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, UNDER as i32, glow::UNSIGNED_BYTE, true, stride, at);
            gl.bind_vertex_array(None);
            gl.use_program(Some(program));
            for (k, name) in ["u_tex", "u_h0", "u_h1", "u_h2", "u_h3"].into_iter().enumerate() {
                gl.uniform_1_i32(gl.get_uniform_location(program, name).as_ref(), k as i32);
            }
            let find = |name: &str| gl.get_uniform_location(program, name);
            let (screen, origin, turn, high, scale) = (find("u_screen"), find("u_origin"), find("u_turn"), find("u_high"), find("u_scale"));
            Ok(Self { program, vao, vertices, indices, screen, origin, turn, high, scale })
        }
    }

    unsafe fn draw(&self, gl: &glow::Context, sheet: &Sheet, texture: glow::Texture, heights: &[glow::Texture], info: &egui::PaintCallbackInfo) {
        let vp = info.viewport_in_pixels();
        let ppp = info.pixels_per_point;
        unsafe {
            let raw = |p: *const u8, n: usize| std::slice::from_raw_parts(p, n);
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.screen.as_ref(), vp.width_px as f32 / ppp, vp.height_px as f32 / ppp);
            gl.uniform_2_f32(self.origin.as_ref(), vp.left_px as f32 / ppp, vp.top_px as f32 / ppp);
            gl.uniform_1_f32(self.high.as_ref(), if sheet.high { 1.0 } else { 0.0 });
            gl.uniform_3_f32(self.scale.as_ref(), sheet.scale, FAR, NEAR);
            let mut turns = [0f32; UNDER * 4];
            for (row, u) in turns.chunks_exact_mut(4).zip(&sheet.under) {
                row.copy_from_slice(&u.turn);
            }
            gl.uniform_4_f32_slice(self.turn.as_ref(), &turns);
            for k in 0..UNDER {
                // Пустому месту — та же картинка: доля у него нулевая, но текстура быть должна.
                gl.active_texture(glow::TEXTURE1 + k as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(heights.get(k).copied().unwrap_or(texture)));
            }
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vertices));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, raw(sheet.vertices.as_ptr().cast(), size_of_val(sheet.vertices.as_slice())), glow::STREAM_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, raw(sheet.indices.as_ptr().cast(), size_of_val(sheet.indices.as_slice())), glow::STREAM_DRAW);
            gl.draw_elements(glow::TRIANGLES, sheet.indices.len() as i32, glow::UNSIGNED_INT, 0);
            gl.bind_vertex_array(None);
        }
    }
}

/// Программа создаётся при первом рисовании: только там есть контекст GL.
#[derive(Clone, Default)]
pub struct Seams {
    gpu: Arc<Mutex<Option<Gpu>>>,
    broken: Arc<AtomicBool>,
}

impl Seams {
    /// Шейдер не собрался (старый драйвер): слой рисуют обычным мягким краем.
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    pub fn paint(&self, painter: &egui::Painter, sheet: Sheet) {
        let this = self.clone();
        let callback = egui_glow::CallbackFn::new(move |info, gl_painter| {
            let gl = gl_painter.gl();
            let Ok(mut gpu) = this.gpu.lock() else { return };
            if gpu.is_none() {
                match unsafe { Gpu::new(gl) } {
                    Ok(g) => *gpu = Some(g),
                    Err(e) => {
                        eprintln!("шейдер швов не собрался: {e}");
                        this.broken.store(true, Ordering::Relaxed);
                        return;
                    }
                }
            }
            let heights: Option<Vec<glow::Texture>> = sheet.under.iter().map(|u| gl_painter.texture(u.height)).collect();
            if let (Some(g), Some(texture), Some(heights)) = (gpu.as_ref(), gl_painter.texture(sheet.texture), heights) {
                unsafe { g.draw(gl, &sheet, texture, &heights, &info) };
            }
        });
        painter.add(egui::PaintCallback { rect: painter.clip_rect(), callback: Arc::new(callback) });
    }
}
