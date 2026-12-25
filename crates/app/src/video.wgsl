struct VideoUniforms {
    panel_size: vec2<f32>,
    frame_number: u32,
    seed: u32,
    content_origin: vec2<f32>,
    content_size: vec2<f32>,
    source_size: vec2<u32>,
    frame_kind: u32,
    _padding0: u32,
    _padding1: vec2<u32>,
    cursor_rect: vec4<f32>,
    cursor_meta: vec4<u32>,
    cursor_blend_mode: u32,
    cursor_visible: u32,
    _cursor_padding: vec2<u32>,
}
@group(0) @binding(0) var<uniform> video: VideoUniforms;
@group(0) @binding(1) var y_plane: texture_2d<f32>;
@group(0) @binding(2) var uv_plane: texture_2d<f32>;
@group(0) @binding(3) var cursor_plane: texture_2d<f32>;
struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var coords = array<vec2<f32>, 3>(vec2<f32>(0.0, 1.0), vec2<f32>(2.0, 1.0), vec2<f32>(0.0, -1.0));
    var output: VertexOutput; output.position = vec4<f32>(positions[index], 0.0, 1.0); output.uv = coords[index]; return output;
}
// Synthetic frames only. A moving dusk landscape gives each demo display
// its own horizon, with visible motion even at a small preview size.
fn demo_hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.11369));
    let n = q + dot(q, q.yx + vec2<f32>(19.19));
    return fract(n.x * n.y);
}
fn demo_ridge(x: f32, offset: f32) -> f32 {
    let u = x + offset;
    return 0.067*sin(7.0*u) + 0.035*sin(16.1*u) + 0.023*sin(27.0*u)
        + 0.009*sin(68.0*u) + 0.003*sin(123.5*u);
}
fn demo_landscape(uv: vec2<f32>, aspect: f32) -> vec3<f32> {
    let t = f32(video.frame_number % 10800u) / 30.0;
    let seed = f32(video.seed % 31u) / 31.0;
    let p = vec2<f32>((uv.x-0.5)*aspect,uv.y);
    let sun = vec2<f32>(0.13*aspect,0.43);
    let r = distance(p,sun);
    let sky = mix(vec3<f32>(0.012,0.017,0.085),vec3<f32>(0.25,0.145,0.61),smoothstep(0.0,0.52,p.y));
    var c = mix(sky,vec3<f32>(1.0,0.34,0.32),smoothstep(0.27,0.67,p.y));
    c += vec3<f32>(0.54,0.16,0.08)*exp(-5.0*r);
    let star = p*49.0;
    let h = demo_hash(floor(star));
    let d = length(fract(star)-vec2<f32>(0.18+0.64*fract(h*51.0),0.18+0.64*fract(h*75.0)));
    c += vec3<f32>(0.68,0.76,1.0)*step(0.88,h)*(1.0-smoothstep(0.01,0.115,d))*(0.65+0.35*sin(h*600.0+2.0*t))*(1.0-smoothstep(0.2,0.4,p.y));
    c = mix(c,vec3<f32>(1.0,0.83,0.57),1.0-smoothstep(0.106,0.109,r));
    let depth = max(0.0,p.y-0.68);
    let wave = sin(155.0*p.y + 2.4*t + 4.0*sin(p.x*23.0 + t));
    let x = p.x+depth*0.067*wave;
    let y = 0.68-abs(p.y-0.68);
    for (var i = 0; i < 4; i++) {
        let k = f32(i);
        let ridge = 0.53 + k*0.059 - abs(x-sun.x)*0.105 + demo_ridge(x+0.018*sin(t*0.35+k),seed+k*4.5);
        let shade = mix(vec3<f32>(0.34,0.126,0.44),vec3<f32>(0.026,0.019,0.116),k/3.0);
        c = mix(c,shade*(1.0+1.8*(y-ridge)),smoothstep(ridge-0.002,ridge+0.002,y));
    }
    if p.y > 0.68 {
        c = mix(c,vec3<f32>(0.07,0.052,0.245),0.45);
        let ripple = demo_hash(vec2<f32>(floor(p.x*31.0+wave),floor(p.y*220.0)));
        c += vec3<f32>(1.0,0.42,0.17)*exp(-abs(x-sun.x)*10.0)*(0.20+0.8*step(0.73,ripple))*(1.0-depth);
        c += vec3<f32>(0.04,0.04,0.09)*ripple;
    }
    let near = 0.94 - 0.29*abs(p.x) + demo_ridge(p.x+0.03*sin(t*0.35),2.4+seed);
    return mix(c,vec3<f32>(0.006,0.006,0.036),smoothstep(near-0.002,near+0.002,p.y));
}
@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let pixel = input.uv * video.panel_size;
    let local = pixel - video.content_origin;
    let size = max(video.content_size, vec2<f32>(1.0, 1.0));
    let inside = all(local >= vec2<f32>(0.0, 0.0)) && all(local < size);
    if !inside { return vec4<f32>(0.003, 0.004, 0.008, 1.0); }
    let uv = local / size;
    var color: vec3<f32>;
    if video.frame_kind == 1u {
        let max_pixel = video.source_size - vec2<u32>(1u, 1u);
        let source_pixel = min(vec2<u32>(uv * vec2<f32>(video.source_size)), max_pixel);
        let luma_sample = textureLoad(y_plane, vec2<i32>(source_pixel), 0).r;
        let chroma_sample = textureLoad(uv_plane, vec2<i32>(source_pixel / vec2<u32>(2u, 2u)), 0).rg;
        let y = (luma_sample * 255.0 - 16.0) / 219.0;
        let cb = (chroma_sample.r * 255.0 - 128.0) / 224.0;
        let cr = (chroma_sample.g * 255.0 - 128.0) / 224.0;
        color = clamp(vec3<f32>(
            y + 1.5748 * cr,
            y - 0.1873 * cb - 0.4681 * cr,
            y + 1.8556 * cb
        ), vec3<f32>(0.0), vec3<f32>(1.0));
    } else if video.frame_kind == 2u {
        color = demo_landscape(uv, size.x / size.y);
    } else {
        color = vec3<f32>(0.003, 0.004, 0.008);
    }

    if video.cursor_visible != 0u {
        let cursor_origin = video.cursor_rect.xy;
        let cursor_size = video.cursor_rect.zw;
        let cursor_end = cursor_origin + cursor_size;
        if all(pixel >= cursor_origin) && all(pixel < cursor_end) {
            let shape_size = max(video.cursor_meta.xy, vec2<u32>(1u, 1u));
            let shape_position = vec2<u32>(floor((pixel - cursor_origin) / cursor_size * vec2<f32>(shape_size)));
            let shape_pixel = min(shape_position, shape_size - vec2<u32>(1u, 1u));
            let source = textureLoad(cursor_plane, vec2<i32>(shape_pixel), 0);
            if video.cursor_blend_mode == 0u {
                // Wire pixels are premultiplied RGBA: src + dst * (1 - alpha).
                color = source.rgb + color * (1.0 - source.a);
            } else {
                let destination_u8 = vec3<u32>(round(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0));
                let source_u8 = vec3<u32>(round(source.rgb * 255.0));
                if video.cursor_blend_mode == 1u {
                    if source.a == 0.0 {
                        color = vec3<f32>(source_u8) / 255.0;
                    } else {
                        color = vec3<f32>(destination_u8 ^ source_u8) / 255.0;
                    }
                } else if video.cursor_blend_mode == 2u {
                    let and_mask = u32(round(source.a * 255.0));
                    let result_u8 = (destination_u8 & vec3<u32>(and_mask)) ^ source_u8;
                    color = vec3<f32>(result_u8) / 255.0;
                }
            }
        }
    }
    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
