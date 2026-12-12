use std::f32::consts::{PI, TAU};
use texelith_core::{MeshData, PreviewMesh, Vertex};

/// Unit-radius bounds; hard edges, UV seams and cap vertices remain split.
/// UV v increases down the image, while tangent-space +Y points up.
pub fn primitive(kind: &PreviewMesh) -> Result<MeshData, crate::GpuError> {
    primitive_with_grid(kind, None)
}

pub(super) fn primitive_with_grid(
    kind: &PreviewMesh,
    grid: Option<u32>,
) -> Result<MeshData, crate::GpuError> {
    let mut mesh = MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    match kind {
        PreviewMesh::PreviewBall => preview_ball(&mut mesh, grid),
        PreviewMesh::RoundedCube => rounded_cube(&mut mesh, grid.map_or(32, |n| (n / 4).max(40))),
        PreviewMesh::Plane => {
            let s = PreviewMesh::PLANE_HALF_EXTENT;
            let steps = grid.unwrap_or(1);
            patch(&mut mesh, steps, |[u, v]| Vertex {
                position: [s * (2. * u - 1.), 0., s * (1. - 2. * v)],
                normal: [0., 1., 0.],
                uv: [u, 1. - v],
                tangent: [1., 0., 0., 1.],
            });
        }
        PreviewMesh::Cube => {
            let s = 1.0 / 3.0f32.sqrt();
            for (n, t, b) in [
                ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
                ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
                ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
                ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
                ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
                ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
            ] {
                patch(&mut mesh, grid.map_or(1, |n| n / 4), |[u, v]| Vertex {
                    position: std::array::from_fn(|i| {
                        n[i] * s + s * ((2. * u - 1.) * t[i] + (2. * v - 1.) * b[i])
                    }),
                    normal: n,
                    uv: [u, 1. - v],
                    tangent: [t[0], t[1], t[2], 1.],
                });
            }
        }
        PreviewMesh::Sphere => {
            let slices = grid.map_or(64, |n| n.max(96));
            let stacks = slices / 2;
            for j in 0..=stacks {
                let phi = PI * j as f32 / stacks as f32;
                for i in 0..=slices {
                    let theta = TAU * (i % slices) as f32 / slices as f32;
                    let radius = if j == 0 || j == stacks { 0. } else { phi.sin() };
                    let n = [radius * theta.sin(), phi.cos(), radius * theta.cos()];
                    mesh.vertices.push(Vertex {
                        position: n,
                        normal: n,
                        uv: [i as f32 / slices as f32, j as f32 / stacks as f32],
                        tangent: [theta.cos(), 0., -theta.sin(), 1.],
                    });
                }
            }
            for j in 0..stacks {
                for i in 0..slices {
                    let a = j * (slices + 1) + i;
                    // One triangle at each pole avoids degenerate geometry.
                    if j > 0 {
                        mesh.indices.extend([a, a + slices + 1, a + 1]);
                    }
                    if j + 1 < stacks {
                        mesh.indices.extend([a + 1, a + slices + 1, a + slices + 2]);
                    }
                }
            }
        }
        PreviewMesh::Cylinder => {
            let r = 1.0 / 2.0f32.sqrt();
            let slices = grid.unwrap_or(64);
            let stacks = grid.map_or(1, |n| n / 2);
            for j in 0..=stacks {
                let v = j as f32 / stacks as f32;
                for i in 0..=slices {
                    let theta = TAU * (i % slices) as f32 / slices as f32;
                    mesh.vertices.push(Vertex {
                        position: [r * theta.sin(), r * (1. - 2. * v), r * theta.cos()],
                        normal: [theta.sin(), 0., theta.cos()],
                        uv: [i as f32 / slices as f32, v],
                        tangent: [theta.cos(), 0., -theta.sin(), 1.],
                    });
                }
            }
            for j in 0..stacks {
                for i in 0..slices {
                    let a = j * (slices + 1) + i;
                    mesh.indices.extend([
                        a,
                        a + slices + 1,
                        a + 1,
                        a + 1,
                        a + slices + 1,
                        a + slices + 2,
                    ]);
                }
            }
            for sign in [-1.0, 1.0] {
                let start = mesh.vertices.len() as u32;
                mesh.vertices.push(Vertex {
                    position: [0., sign * r, 0.],
                    normal: [0., sign, 0.],
                    uv: [0.5, 0.5],
                    tangent: [1., 0., 0., 1.],
                });
                let rings = grid.map_or(1, |n| n / 4);
                for ring in 0..rings {
                    let radius = (ring + 1) as f32 / rings as f32;
                    for i in 0..=slices {
                        let theta = TAU * (i % slices) as f32 / slices as f32;
                        let (x, z) = (radius * theta.sin(), radius * theta.cos());
                        mesh.vertices.push(Vertex {
                            position: [x * r, sign * r, z * r],
                            normal: [0., sign, 0.],
                            uv: [0.5 + 0.5 * x, 0.5 + 0.5 * sign * z],
                            tangent: [1., 0., 0., 1.],
                        });
                    }
                    for i in 0..slices {
                        let a = start + 1 + ring * (slices + 1) + i;
                        let mut triangle = |mut indices: [u32; 3]| {
                            if sign < 0. {
                                indices.swap(1, 2);
                            }
                            mesh.indices.extend(indices);
                        };
                        if ring == 0 {
                            triangle([start, a, a + 1]);
                        } else {
                            let inner = a - slices - 1;
                            triangle([inner, a, a + 1]);
                            triangle([inner, a + 1, inner + 1]);
                        }
                    }
                }
            }
        }
        PreviewMesh::Custom(_) => {
            return Err(crate::GpuError(
                "primitive generator requires a built-in mesh".into(),
            ));
        }
    }
    Ok(mesh)
}
fn patch(mesh: &mut MeshData, steps: u32, vertex: impl Fn([f32; 2]) -> Vertex) {
    let start = mesh.vertices.len() as u32;
    for j in 0..=steps {
        for i in 0..=steps {
            mesh.vertices
                .push(vertex([i as f32 / steps as f32, j as f32 / steps as f32]));
        }
    }
    for j in 0..steps {
        for i in 0..steps {
            let a = start + j * (steps + 1) + i;
            mesh.indices
                .extend([a, a + 1, a + steps + 2, a, a + steps + 2, a + steps + 1]);
        }
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.map(|x| x / length)
}

/// Lathed sphere and pedestal. The only longitude seam faces -Z; arc-length V
/// gives the groove and base the same density as the sphere's equator.
fn preview_ball(mesh: &mut MeshData, grid: Option<u32>) {
    let slices = grid.map_or(96, |n| n.max(112));
    let mut profile = Vec::new();
    for j in 0..=48 {
        let phi = 2.25 * j as f32 / 48.;
        profile.push([0.78 * phi.sin(), 0.17 + 0.78 * phi.cos()]);
    }
    profile.extend([
        [0.58, -0.35],
        [0.57, -0.39],
        [0.58, -0.42],
        [0.63, -0.44],
        [0.69, -0.46],
        [0.72, -0.49],
        [0.73, -0.52],
        [0.73, -0.56],
        [0.72, -0.58],
        [0.68, -0.60],
        [0.67, -0.62],
        [0.67, -0.64],
        [0.68, -0.66],
        [0.72, -0.68],
        [0.73, -0.70],
        [0.73, -0.74],
        [0.72, -0.77],
        [0.69, -0.80],
        [0.65, -0.81],
        [0.4, -0.81],
        [0., -0.81],
    ]);
    let radius = profile
        .iter()
        .map(|[r, y]| (r * r + y * y).sqrt())
        .fold(0.0f32, f32::max);
    if let Some(grid) = grid.filter(|&grid| grid > 64) {
        let mut dense = vec![profile[0]];
        for pair in profile.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let steps = (length * grid as f32 / 5.).ceil() as u32;
            for step in 1..steps {
                let t = step as f32 / steps as f32;
                dense.push(std::array::from_fn(|i| a[i] + t * (b[i] - a[i])));
            }
            dense.push(b);
        }
        profile = dense;
    }
    let mut arc = 0.;
    for (j, &[r, y]) in profile.iter().enumerate() {
        let previous = profile[j.saturating_sub(1)];
        let next = profile[(j + 1).min(profile.len() - 1)];
        if j > 0 {
            arc += (r - previous[0]).hypot(y - previous[1]);
        }
        let [nr, ny, _] = if j == 0 {
            [0., 1., 0.]
        } else {
            normalize([previous[1] - next[1], next[0] - previous[0], 0.])
        };
        for i in 0..=slices {
            let theta = PI + TAU * (i % slices) as f32 / slices as f32;
            mesh.vertices.push(Vertex {
                position: [
                    r * theta.sin() / radius,
                    y / radius,
                    r * theta.cos() / radius,
                ],
                normal: [nr * theta.sin(), ny, nr * theta.cos()],
                uv: [i as f32 / slices as f32, arc / (TAU * 0.78)],
                tangent: [theta.cos(), 0., -theta.sin(), 1.],
            });
        }
    }
    for j in 0..profile.len() as u32 - 1 {
        for i in 0..slices {
            let a = j * (slices + 1) + i;
            if profile[j as usize][0] > 0. {
                mesh.indices.extend([a, a + slices + 1, a + 1]);
            }
            if profile[j as usize + 1][0] > 0. {
                mesh.indices.extend([a + 1, a + slices + 1, a + slices + 2]);
            }
        }
    }
}

/// Six tessellated rounded-box patches. Flat face UVs remain undistorted;
/// normals and analytic UV tangents continue smoothly around the bevels.
fn rounded_cube(mesh: &mut MeshData, steps: u32) {
    let half = 0.58;
    let inner = 0.38;
    for (n, t, b) in [
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
        ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
    ] {
        let start = mesh.vertices.len() as u32;
        for j in 0..=steps {
            for i in 0..=steps {
                let x = half * ((2 * i as i32 - steps as i32) as f32 / steps as f32);
                let y = half * ((2 * j as i32 - steps as i32) as f32 / steps as f32);
                let p: [f32; 3] = std::array::from_fn(|k| n[k] * half + t[k] * x + b[k] * y);
                let q = p.map(|v| v.clamp(-inner, inner));
                let delta: [f32; 3] = std::array::from_fn(|k| p[k] - q[k]);
                // The same bevel edge is generated by two faces. A wider sum
                // keeps its normal identical when the face axes are permuted.
                let length = delta
                    .map(|v| f64::from(v).powi(2))
                    .iter()
                    .sum::<f64>()
                    .sqrt() as f32;
                let normal = delta.map(|v| v / length);
                let tangent = if x.abs() <= inner {
                    t
                } else {
                    let dot = t.iter().zip(normal).map(|(a, b)| a * b).sum::<f32>();
                    normalize(std::array::from_fn(|k| t[k] - normal[k] * dot))
                };
                mesh.vertices.push(Vertex {
                    position: std::array::from_fn(|k| q[k] + (half - inner) * normal[k]),
                    normal,
                    uv: [i as f32 / steps as f32, 1. - j as f32 / steps as f32],
                    tangent: [tangent[0], tangent[1], tangent[2], 1.],
                });
            }
        }
        for j in 0..steps {
            for i in 0..steps {
                let a = start + j * (steps + 1) + i;
                mesh.indices
                    .extend([a, a + 1, a + steps + 2, a, a + steps + 2, a + steps + 1]);
            }
        }
    }
}
