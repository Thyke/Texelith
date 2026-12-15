struct Scene {
    camera: vec4<f32>, focus: vec4<f32>, light: vec4<f32>, reserved: vec4<f32>,
    options: vec4<f32>, background: vec4<f32>,
    // x: tone mapping, y: display exposure, z: validation, w: shadow softness.
    display: vec4<f32>,
}
@group(0) @binding(0) var<uniform> scene: Scene;
@group(1) @binding(0) var albedo_map: texture_2d<f32>;
@group(1) @binding(1) var normal_map: texture_2d<f32>;
@group(1) @binding(2) var roughness_map: texture_2d<f32>;
@group(1) @binding(3) var metallic_map: texture_2d<f32>;
@group(1) @binding(4) var ao_map: texture_2d<f32>;
@group(1) @binding(5) var height_map: texture_2d<f32>;
@group(1) @binding(6) var<uniform> material: Material;
@group(2) @binding(0) var<uniform> object: mat4x4<f32>;
@group(2) @binding(1) var<storage, read> seams: array<vec2<u32>>;
struct VertexInput { @location(0) position: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) uv: vec2<f32>, @location(3) tangent: vec4<f32> }
struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) base_position: vec3<f32>,
    @location(5) height_gradient: vec2<f32>,
}
fn unit(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    return select(fallback, v * inverseSqrt(max(dot(v,v), 1e-20)), dot(v,v) > 1e-20);
}
fn camera_back() -> vec3<f32> {
    return vec3(sin(scene.camera.x)*cos(scene.camera.y), sin(scene.camera.y), cos(scene.camera.x)*cos(scene.camera.y));
}
fn rim_weight(uv: vec2<f32>) -> f32 {
    let rim = material.reserved0.w;
    if rim <= 0.0 { return 1.0; }
    let border = min(uv, vec2(1.0) - uv);
    return smoothstep(0.0, rim, min(border.x, border.y));
}

fn displaced_position(v: VertexInput, index: u32, level: i32, rim: f32) -> vec3<f32> {
    let strength = material.metal_normal.z;
    if seams[0].x != 0u {
        let weld = seams[1u + index].x;
        if weld != 0u {
            let normal = bitcast<vec3<f32>>(vec3(seams[weld + 1u], seams[weld + 2u].x));
            let height = bitcast<f32>(seams[weld].y);
            return v.position + normal * (height * strength);
        }
    }
    let height = vertex_height(v.uv, level) - material.metal_normal.w;
    return v.position + unit(v.normal, vec3(0.0, 0.0, 1.0)) * (height * strength * rim);
}

fn displacement_gradient(uv: vec2<f32>, level: i32) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(height_map, level));
    let tiles = max(material.reserved1.x, 1.0);
    let step = max(vec2(material.reserved0.y), 0.5 / (size * tiles));
    let du = vec2(step.x, 0.0);
    let dv = vec2(0.0, step.y);
    return vec2(
        vertex_height(uv + du, level) - vertex_height(uv - du, level),
        vertex_height(uv + dv, level) - vertex_height(uv - dv, level),
    ) / (2.0 * step);
}
@vertex fn vertex(v: VertexInput, @builtin(vertex_index) index: u32) -> Surface {
    let back = camera_back();
    let right = unit(cross(vec3(0.0,1.0,0.0),back),vec3(1.0,0.0,0.0));
    let up = cross(back,right);
    let eye = scene.focus.xyz + back*scene.camera.z;
    var position = v.position;
    var height_gradient = vec2(0.0);
    if material.metal_normal.z > 0.0 {
        let level = displacement_mip();
        let rim = rim_weight(v.uv);
        position = displaced_position(v, index, level, rim);
        // Fade shading toward the base normal at the preview-only rim.
        height_gradient = displacement_gradient(v.uv, level) * (material.metal_normal.z * rim);
    }
    let p = (object * vec4(position, 1.0)).xyz;
    let view = p-eye;
    let z = -dot(view,back);
    // Right-handed camera, wgpu depth [0,1].
    let near = 0.01;
    let far = 2000000.0;
    let rotation = mat3x3(object[0].xyz,object[1].xyz,object[2].xyz);
    let cofactors = mat3x3(cross(rotation[1],rotation[2]),cross(rotation[2],rotation[0]),cross(rotation[0],rotation[1]));
    let det = dot(rotation[0],cofactors[0]);
    let inverse_transpose = cofactors * (sign(det) / max(abs(det),1e-12));
    var out: Surface;
    out.clip = vec4(dot(view,right)*scene.options.x/scene.camera.w, dot(view,up)*scene.options.x, (far*z-far*near)/(far-near), z);
    out.position = p;
    out.normal = unit(inverse_transpose*v.normal,vec3(0.0,0.0,1.0));
    out.tangent = vec4(unit(rotation*v.tangent.xyz,vec3(1.0,0.0,0.0)),v.tangent.w*sign(det));
    out.uv = v.uv;
    out.base_position = (object * vec4(v.position, 1.0)).xyz;
    out.height_gradient = height_gradient;
    return out;
}
fn sample_map(map: texture_2d<f32>, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(map));
    let footprint = max(length(dx*size),length(dy*size));
    let lod = clamp(log2(max(footprint,1.0)),0.0,f32(textureNumLevels(map)-1u));
    let lo = i32(floor(lod));
    let hi = min(lo+1,i32(textureNumLevels(map))-1);
    return mix(sample_level(map,uv,lo),sample_level(map,uv,hi),fract(lod));
}
fn direct_brdf(color: vec3<f32>, r: f32, m: f32, nv: f32, nl: f32, nh: f32, vh: f32) -> vec3<f32> {
    if nv <= 0.0 || nl <= 0.0 { return vec3(0.0); }
    let alpha=max(r*r,0.0025);
    let a2=alpha*alpha;
    // This algebra avoids cancellation at nh=1 with minimum roughness.
    let denominator=(1.0-nh*nh)+nh*nh*a2;
    let distribution=a2/max(3.14159265359*denominator*denominator,1e-12);
    let visibility=0.5/max(nl*sqrt(nv*nv*(1.0-a2)+a2)+nv*sqrt(nl*nl*(1.0-a2)+a2),1e-8);
    let f0=mix(vec3(0.04),color,m);
    let fresnel=f0+(1.0-f0)*pow(1.0-vh,5.0);
    return ((1.0-fresnel)*(1.0-m)*color/3.14159265359+distribution*visibility*fresnel)*nl;
}
@fragment fn fragment(s: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Derivatives precede tile wrapping/POM so discontinuities cannot select
    // a spurious mip or violate derivative uniformity inside the ray march.
    let uv_dx = dpdx(s.uv);
    let uv_dy = dpdy(s.uv);
    let dx = uv_dx * material.reserved1.x;
    let dy = uv_dy * material.reserved1.x;
    let base_dx = dpdx(s.base_position);
    let base_dy = dpdy(s.base_position);
    let grid_uv = s.uv * 16.0;
    let grid_width = max(fwidth(grid_uv), vec2(0.001));
    let grid_distance = abs(fract(grid_uv + 0.5) - 0.5) / grid_width;
    let grid = (1.0 - clamp(min(grid_distance.x, grid_distance.y), 0.0, 1.0))
        * (1.0 - smoothstep(0.25, 0.85, max(grid_width.x, grid_width.y)));
    if scene.options.w < 0.0 {
        let cells = vec2<i32>(floor(s.uv * 12.0));
        let even = ((cells.x + cells.y) & 1) == 0;
        let checker = mix(select(0.135, 0.31, even), 0.215, smoothstep(0.3, 1.0, max(grid_width.x, grid_width.y)));
        return vec4(vec3(checker + grid * scene.options.z * 0.18), 0.75);
    }
    // Back faces reach here only in a double-sided preview: shade them with
    // the reversed surface normal.
    let base_normal = unit(s.normal, vec3(0.0, 0.0, 1.0)) * select(-1.0, 1.0, front);
    let u_axis = cross(base_dy, base_normal);
    let v_axis = cross(base_normal, base_dx);
    let area = dot(base_dx, u_axis);
    var geometric = base_normal;
    if abs(area) > 1e-12 && material.metal_normal.z > 0.0 {
        // Interpolated height slopes adjust the smooth source frame before
        // applying the material normal map. Displaced triangle faces never
        // supply the shading frame.
        let gradient = (u_axis * dot(s.height_gradient, uv_dx) + v_axis * dot(s.height_gradient, uv_dy)) / area;
        geometric = unit(base_normal - gradient, base_normal);
    }
    let tangent=unit(s.tangent.xyz-geometric*dot(geometric,s.tangent.xyz),vec3(1.0,0.0,0.0));
    let bitangent=cross(geometric,tangent)*s.tangent.w;
    let eye=scene.focus.xyz+camera_back()*scene.camera.z;
    let v=unit(eye-s.position,geometric);
    let turns=tile_rotation(s.uv);
    let uv=pom_uv(height_map,tiled_uv(s.uv,turns),tile_view(vec3(dot(v,tangent),-dot(v,bitangent),dot(v,geometric)),turns),material.reserved0);
    if scene.options.w > 0.0 {
        var channel = vec3(0.0);
        switch i32(scene.options.w) {
            case 1: { channel = sample_map(albedo_map, uv, dx, dy).rgb; }
            case 2: {
                channel = sample_map(normal_map, uv, dx, dy).xyz;
                channel.y *= material.metal_normal.y;
                channel = unit(tile_normal(channel, turns), vec3(0.0, 0.0, 1.0)) * 0.5 + 0.5;
            }
            case 3: { channel = vec3(sample_map(roughness_map, uv, dx, dy).r); }
            case 4: { channel = vec3(sample_map(metallic_map, uv, dx, dy).r); }
            case 5: { channel = vec3(sample_map(ao_map, uv, dx, dy).r); }
            case 6: { channel = vec3(sample_map(height_map, uv, dx, dy).r); }
            default: {}
        }
        if scene.options.w > 1.0 {
            // Match the raw codes in the flat map inspector.
            let code = clamp(channel, vec3(0.0), vec3(1.0));
            channel = select(pow((code + 0.055) / 1.055, vec3(2.4)), code / 12.92, code <= vec3(0.04045));
        }
        return vec4(mix(channel, vec3(0.55), grid * scene.options.z * 0.3), 0.75);
    }
    var mapped=sample_map(normal_map,uv,dx,dy).xyz;
    mapped.y *= material.metal_normal.y;
    mapped=tile_normal(mapped,turns);
    let normal_variance = max(0.0, 1.0 - dot(mapped,mapped) - 0.001);
    mapped=unit(mapped,vec3(0.0,0.0,1.0));
    let n=unit(tangent*mapped.x+bitangent*mapped.y+geometric*mapped.z,geometric);
    let l=scene.light.xyz;
    let h=unit(v+l,geometric);
    let color=clamp(sample_map(albedo_map,uv,dx,dy).rgb*material.color_roughness.rgb,vec3(0.0),vec3(1.0));
    let roughness=clamp(select(sample_map(roughness_map,uv,dx,dy).x,material.color_roughness.w,material.color_roughness.w>=0.0),0.0,1.0);
    // Broaden unresolved GGX lobes using normal-map mip variance and the
    // screen-space normal footprint, rather than clipping bright highlights.
    let ndx = dpdx(n);
    let ndy = dpdy(n);
    let variance = min(0.25, normal_variance + 0.5*(dot(ndx,ndx)+dot(ndy,ndy)));
    let r = max(roughness, pow(variance,0.25));
    let m=clamp(select(sample_map(metallic_map,uv,dx,dy).x,material.metal_normal.x,material.metal_normal.x>=0.0),0.0,1.0);
    // AO attenuates indirect diffuse only.
    let direct=direct_brdf(color,r,m,max(dot(n,v),0.0),max(dot(n,l),0.0),clamp(dot(n,h),0.0,1.0),clamp(dot(v,h),0.0,1.0));
    let direct_radiance = direct * scene.light.w * direct_visibility(s.position, geometric);
    let ao = clamp(sample_map(ao_map, uv, dx, dy).x, 0.0, 1.0);
    // The directional shadow never attenuates the environment's diffuse or specular light.
    let lit = direct_radiance + indirect(color, r, m, n, v, ao);
    if scene.display.z > 0.5 {
        // Albedo outside the PBR range: a flat mark (alpha 0.75 skips the curve).
        let mark = albedo_mark(color, m);
        if mark.a > 0.0 {
            return vec4(mark.rgb * (0.6 + 0.4 * max(dot(n, v), 0.0)), 0.75);
        }
    }
    let radiance=mix(lit, vec3(0.55), grid * scene.options.z * 0.45);
    // Preserve linear HDR until the display pass. Alpha marks covered material
    // (the background clear uses zero); final display is always opaque.
    return vec4(min(radiance*exp2(scene.focus.w),vec3(65504.0)),1.0);
}
