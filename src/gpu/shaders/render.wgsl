@group(0) @binding(0)
var<uniform> constants: Constants;

@group(0) @binding(5)
var<storage, read_write> positions: array<vec2f>;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
    let particle_pos = positions[instance_index];

    // Hardcode a square
    var pos = array<vec2<f32>, 6>(
            vec2<f32>(-1.0, -1.0),
            vec2<f32>(1.0, -1.0),
            vec2<f32>(-1.0, 1.0),
            vec2<f32>(1.0, -1.0),
            vec2<f32>(1.0, 1.0),
            vec2<f32>(-1.0, 1.0),
        );
    let quad_pos = pos[vertex_index];

    let pixel_pos = particle_pos + (quad_pos * constants.radius);
    let screen_size = vec2<f32>(constants.width, constants.height);
    let clip_pos = (pixel_pos / screen_size) * 2.0 - 1.0;

    let final_clip_pos = vec2<f32>(clip_pos.x, -clip_pos.y);

    var out: VertexOutput;
    out.clip_position = vec4<f32>(final_clip_pos, 0.0, 1.0);
    out.local_pos = quad_pos; // Pass local -1 to +1 coordinate to fragment shader
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Shave off the corners to make a perfect circle
    if dot(in.local_pos, in.local_pos) > 1.0 {
        discard;
    }

    // Blue!
    return vec4<f32>(0.1, 0.5, 1.0, 1.0);
}
