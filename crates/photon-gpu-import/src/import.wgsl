// NV12 imported from a DMA-BUF, converted to RGBA in one pass. The output texture is
// the same size as the picture, so every fragment reads its own luma texel; chroma is
// one texel per 2x2 block, read without filtering.

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var chroma: texture_2d<f32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
}

// One triangle that covers the whole target.
@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOutput {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    var out: VertexOutput;
    out.position = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

// BT.601 studio range (black 16, white 235), the same coefficients as picture.wesl and `i420_to_rgba`.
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

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(in.position.xy);
    let y = textureLoad(luma, pixel, 0).r;
    let uv = textureLoad(chroma, pixel / 2u, 0).rg;
    let rgb = clamp(bt601(y, uv.x, uv.y), vec3<f32>(0.0), vec3<f32>(1.0));
    // The target is sRGB: write linear light and let the store encode it.
    return vec4<f32>(srgb_to_linear(rgb), 1.0);
}
