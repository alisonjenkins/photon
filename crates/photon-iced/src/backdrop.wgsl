// Photon's backdrop: a still night sky behind the floating islands (spec 017, T091).
//
// Drawn from the pixel position alone: a deep blue gradient, two faint nebula glows in the
// accent's blue and violet, and stars scattered by a hash of their grid cell, so the same
// window size always shows the same sky. It has no time input: it changes only when iced
// redraws for another reason, so it costs nothing while the window is idle.

struct Sky {
    // The widget's top-left corner and size, in physical pixels.
    origin: vec2<f32>,
    size: vec2<f32>,
    // 1 when the target is an sRGB format, so colours written here are linear.
    srgb_target: u32,
    // How many physical pixels make a logical one.
    scale: f32,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> sky: Sky;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    return vec4<f32>((corner * 2.0 - 1.0) * vec2<f32>(1.0, -1.0), 0.0, 1.0);
}

fn hash(cell: vec2<f32>) -> vec4<f32> {
    var p = fract(vec4<f32>(cell.xyxy) * vec4<f32>(0.1031, 0.1030, 0.0973, 0.1099));
    p = p + dot(p, p.wzxy + 33.33);
    return fract((p.xxyz + p.yzzw) * p.zywx);
}

// One layer of stars on a grid of `cell` logical pixels, `density` of the cells lit.
fn stars(p: vec2<f32>, cell: f32, density: f32, salt: f32) -> vec3<f32> {
    let id = floor(p / cell);
    let h = hash(id + salt);
    if (h.x > density) {
        return vec3<f32>(0.0);
    }
    let centre = (id + 0.15 + 0.7 * h.yz) * cell;
    let radius = mix(0.5, 1.6, h.w * h.w * h.w);
    let d = distance(p, centre);
    let core = 1.0 - smoothstep(radius - 0.4, radius + 0.6, d);
    let halo = 0.12 * (1.0 - smoothstep(radius, radius * 4.0, d));
    let glow = (core + halo) * mix(0.35, 0.95, fract(h.y * 7.0));
    // Mostly blue-white, some pink and teal, as Bevy's particles.
    let tint = fract(h.z * 13.0);
    var colour = vec3<f32>(0.80, 0.86, 1.0);
    if (tint > 0.86) {
        colour = vec3<f32>(0.95, 0.62, 0.86);
    } else if (tint > 0.74) {
        colour = vec3<f32>(0.55, 0.80, 0.85);
    }
    return colour * glow;
}

fn glow(p: vec2<f32>, centre: vec2<f32>, reach: f32, colour: vec3<f32>) -> vec3<f32> {
    let d = distance(p, centre) / reach;
    return colour * exp(-d * d * 2.2);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = position.xy - sky.origin;
    let p = pixel / sky.scale;
    let size = sky.size / sky.scale;
    let v = clamp(pixel.y / max(sky.size.y, 1.0), 0.0, 1.0);
    // The night sky: BACKDROP at the top, a touch bluer at the foot.
    var colour = mix(vec3<f32>(0.024, 0.031, 0.059), vec3<f32>(0.035, 0.047, 0.098), v);
    let span = max(size.x, size.y);
    colour += glow(p, vec2<f32>(size.x * 0.18, size.y * 0.12), span * 0.45, vec3<f32>(0.416, 0.659, 1.0) * 0.07);
    colour += glow(p, vec2<f32>(size.x * 0.86, size.y * 0.92), span * 0.5, vec3<f32>(0.541, 0.490, 1.0) * 0.07);
    colour += stars(p, 46.0, 0.28, 0.0);
    colour += stars(p, 97.0, 0.35, 17.0) * 1.2;
    colour = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    if (sky.srgb_target == 1u) {
        colour = to_linear(colour);
    }
    return vec4<f32>(colour, 1.0);
}
