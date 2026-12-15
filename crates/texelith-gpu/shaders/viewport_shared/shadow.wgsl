struct ShadowScene {
    light_x: vec4<f32>,
    light_y: vec4<f32>,
    light_z: vec4<f32>,
    ground_rect: vec4<f32>, // min XZ, max XZ
    ground: vec4<f32>, // height, light elevation sine, shadow strength, world texel size
}
@group(3) @binding(0) var<uniform> shadow: ShadowScene;
@group(3) @binding(1) var shadow_map: texture_depth_2d;
@group(3) @binding(2) var shadow_sampler: sampler_comparison;

fn light_space(position: vec3<f32>) -> vec3<f32> {
    let p = vec4(position, 1.0);
    return vec3(dot(shadow.light_x, p), dot(shadow.light_y, p), dot(shadow.light_z, p));
}

@vertex fn shadow_vertex(v: VertexInput, @builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var position = v.position;
    if material.metal_normal.z > 0.0 {
        position = displaced_position(v, index, displacement_mip(), rim_weight(v.uv));
    }
    return vec4(light_space((object * vec4(position, 1.0)).xyz), 1.0);
}

fn direct_visibility(position: vec3<f32>, normal: vec3<f32>) -> f32 {
    let p = light_space(position);
    let projection = vec2(0.5, -0.5);
    let uv = p.xy * projection + 0.5;
    // Move the comparison depth along the receiving surface with each tap.
    // Otherwise wider filters shadow a sloped surface with its own neighbors.
    let dx = dpdx(vec3(uv, p.z));
    let dy = dpdy(vec3(uv, p.z));
    let det = dx.x * dy.y - dx.y * dy.x;
    var slope = vec2(0.0);
    if abs(det) > 1e-12 {
        slope = vec2(dx.z * dy.y - dy.z * dx.y, dx.x * dy.z - dy.x * dx.z) / det;
    }
    if any(uv <= vec2(0.0)) || any(uv >= vec2(1.0)) || p.z < 0.0 {
        return 1.0;
    }
    // Use the geometric normal so detail in the normal map cannot move a shadow.
    // A fraction of a shadow texel detaches the comparison from the receiver
    // at grazing angles. The raster slope bias handles the remaining depth error.
    let grazing = 1.0 - clamp(dot(normal, scene.light.xyz), 0.0, 1.0);
    let biased = light_space(position + normal * (0.35 * grazing * shadow.ground.w));
    let sample_uv = biased.xy * projection + 0.5;
    let depth = biased.z - 0.00002;
    let softness = scene.display.w;
    if softness <= 0.0 {
        let visible = textureSampleCompareLevel(shadow_map, shadow_sampler, sample_uv, min(depth, 0.99998));
        return mix(1.0, visible, shadow.ground.z);
    }
    let step = softness * 0.003;
    let a = step * vec2(-0.9, -0.4);
    let b = step * vec2(0.4, -0.9);
    let c = -a;
    let d = -b;
    // Each comparison is bilinear. Four taps keep the cost independent of map size.
    let visible = 0.25 * (
        textureSampleCompareLevel(shadow_map, shadow_sampler, sample_uv + a, min(depth + dot(slope, a), 0.99998)) +
        textureSampleCompareLevel(shadow_map, shadow_sampler, sample_uv + b, min(depth + dot(slope, b), 0.99998)) +
        textureSampleCompareLevel(shadow_map, shadow_sampler, sample_uv + c, min(depth + dot(slope, c), 0.99998)) +
        textureSampleCompareLevel(shadow_map, shadow_sampler, sample_uv + d, min(depth + dot(slope, d), 0.99998)));
    return mix(1.0, visible, shadow.ground.z);
}

struct Ground {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
}

@vertex fn ground_vertex(@builtin(vertex_index) index: u32) -> Ground {
    let corners = array<vec2<f32>, 4>(vec2(0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0));
    let xz = mix(shadow.ground_rect.xy, shadow.ground_rect.zw, corners[index]);
    let back = camera_back();
    let right = unit(cross(vec3(0.0, 1.0, 0.0), back), vec3(1.0, 0.0, 0.0));
    let up = cross(back, right);
    let eye = scene.focus.xyz + back * scene.camera.z;
    var out: Ground;
    out.world = vec3(xz.x, shadow.ground.x, xz.y);
    let view = out.world - eye;
    let z = -dot(view, back);
    // Test against clear depth only. The catcher never replaces model pixels
    // or writes pick depth, even where displacement crosses the ground.
    out.clip = vec4(dot(view, right) * scene.options.x / scene.camera.w, dot(view, up) * scene.options.x, z, z);
    if eye.y <= shadow.ground.x || shadow.ground.y <= 0.0 {
        out.clip = vec4(2.0, 2.0, 2.0, 1.0);
    }
    return out;
}

@fragment fn ground_fragment(s: Ground) -> @location(0) vec4<f32> {
    let shade = (1.0 - direct_visibility(s.world, vec3(0.0, 1.0, 0.0))) * smoothstep(0.0, 0.12, shadow.ground.y);
    let border = min(s.world.xz - shadow.ground_rect.xy, shadow.ground_rect.zw - s.world.xz);
    let fade = smoothstep(0.0, 0.03, min(border.x, border.y));
    // The catcher writes only alpha. Negative alpha marks background attenuation.
    return vec4(0.0, 0.0, 0.0, -0.55 * shade * fade);
}
