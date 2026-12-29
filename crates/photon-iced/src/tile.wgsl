// Draws one video tile's picture, fitted inside the tile with its aspect ratio kept.
//
// RGBA pictures (`mode == 0`) are one Rgba8Unorm texture at binding 1. I420 pictures
// (`mode == 1`) are three R8Unorm planes at bindings 1, 2 and 3, the chroma planes at half
// size, converted here with BT.601 studio range (black 16, white 235): the same coefficients as Bevy's tile shader
// and `photon_codec::i420_to_rgba`. Textures hold sRGB-encoded values; when the target
// is an sRGB format the result is decoded to linear, so the blend unit encodes it back.
// GPU pictures (`mode == 2`) are one Rgba8UnormSrgb texture at binding 1, converted from
// NV12 on the GPU; sampling decodes it to linear, so a non-sRGB target encodes it again.

struct Tile {
    // The picture's size inside the tile, from 0 to 1 on each side.
    scale: vec2<f32>,
    mode: u32,
    srgb_target: u32,
    // The part of the picture shown over the whole tile: left, top, width, height, from 0 to 1.
    view: vec4<f32>,
    // The drawn picture's width and height and the radius of its corners, in pixels.
    shape: vec4<f32>,
}

@group(0) @binding(0) var<uniform> tile: Tile;
@group(0) @binding(1) var plane0: texture_2d<f32>;
@group(0) @binding(2) var plane1: texture_2d<f32>;
@group(0) @binding(3) var plane2: texture_2d<f32>;
@group(0) @binding(4) var pixels: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // The place in the drawn picture, from 0 to 1.
    @location(1) place: vec2<f32>,
}

// A quad as a four-vertex triangle strip, scaled about the tile's centre.
@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOutput {
    let corner = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    var out: VertexOutput;
    out.position = vec4<f32>((corner * 2.0 - 1.0) * vec2<f32>(1.0, -1.0) * tile.scale, 0.0, 1.0);
    out.uv = tile.view.xy + corner * tile.view.zw;
    out.place = corner;
    return out;
}

fn bt601(y: f32, u: f32, v: f32) -> vec3<f32> {
    let light = (y * 255.0 - 16.0) / 219.0;
    let cb = (u * 255.0 - 128.0) / 224.0;
    let cr = (v * 255.0 - 128.0) / 224.0;
    return vec3<f32>(
        light + 1.402 * cr,
        light - 0.344136 * cb - 0.714136 * cr,
        light + 1.772 * cb,
    );
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, c <= vec3<f32>(0.0031308));
}

// How much of the pixel at `place` is inside the round corners.
fn inside(place: vec2<f32>) -> f32 {
    let radius = tile.shape.z;
    if radius <= 0.0 {
        return 1.0;
    }
    let past = abs(place - 0.5) * tile.shape.xy - tile.shape.xy * 0.5 + radius;
    return clamp(radius + 0.5 - length(max(past, vec2<f32>(0.0))), 0.0, 1.0);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cover = inside(in.place);
    var rgb: vec3<f32>;
    if tile.mode == 2u {
        rgb = textureSample(plane0, pixels, in.uv).rgb;
        if tile.srgb_target == 0u {
            rgb = linear_to_srgb(rgb);
        }
        return vec4<f32>(rgb, cover);
    }
    if tile.mode == 0u {
        rgb = textureSample(plane0, pixels, in.uv).rgb;
    } else {
        let y = textureSample(plane0, pixels, in.uv).r;
        let u = textureSample(plane1, pixels, in.uv).r;
        let v = textureSample(plane2, pixels, in.uv).r;
        rgb = clamp(bt601(y, u, v), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if tile.srgb_target != 0u {
        rgb = srgb_to_linear(rgb);
    }
    return vec4<f32>(rgb, cover);
}
