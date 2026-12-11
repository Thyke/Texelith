//! Time a cold 2K bake on the native adapter, or write the low-poly UI fixture.
use std::{
    io::{BufWriter, Write},
    path::Path,
    time::Instant,
};
use texelith_core::{Extent, MeshData, MeshMapKey, ModelGeometry, Vertex};
use texelith_gpu::mesh_maps::MeshBakeCache;

const FACES: [[[f32; 3]; 3]; 6] = [
    [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
    [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
    [[0., 1., 0.], [1., 0., 0.], [0., 0., -1.]],
    [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
    [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
    [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
];

fn stepped_block(subdivisions: u32) -> ModelGeometry {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut triangle_parts = Vec::new();
    let cells = [[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [-0.5, 0.5, 0.]];
    let columns = subdivisions + 1;
    let mut face = 0_u32;
    for center in cells {
        for [normal, u, v] in FACES {
            if cells.contains(&std::array::from_fn(|axis| center[axis] + normal[axis])) {
                continue;
            }
            let first = vertices.len() as u32;
            for row in 0..columns {
                for col in 0..columns {
                    let x = col as f32 / subdivisions as f32;
                    let y = row as f32 / subdivisions as f32;
                    vertices.push(Vertex {
                        position: std::array::from_fn(|axis| {
                            center[axis]
                                + normal[axis] * 0.5
                                + u[axis] * (x - 0.5)
                                + v[axis] * (y - 0.5)
                        }),
                        normal,
                        uv: [
                            0.02 + (face % 4) as f32 * 0.25 + 0.20 * x,
                            0.02 + (face / 4) as f32 * 0.25 + 0.20 * y,
                        ],
                        tangent: [u[0], u[1], u[2], 1.],
                    });
                }
            }
            for row in 0..subdivisions {
                for col in 0..subdivisions {
                    let i = first + row * columns + col;
                    indices.extend([i, i + 1, i + columns, i + 1, i + columns + 1, i + columns]);
                    triangle_parts.extend([face; 2]);
                }
            }
            face += 1;
        }
    }
    ModelGeometry {
        mesh: MeshData { vertices, indices },
        triangle_parts,
    }
}

fn write_obj(path: &Path) -> std::io::Result<()> {
    let mesh = stepped_block(1).mesh;
    let mut file = BufWriter::new(std::fs::File::create(path)?);
    for vertex in &mesh.vertices {
        let [x, y, z] = vertex.position;
        let [u, v] = vertex.uv;
        let [nx, ny, nz] = vertex.normal;
        writeln!(file, "v {x} {y} {z}\nvt {u} {v}\nvn {nx} {ny} {nz}")?;
    }
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|index| index + 1);
        writeln!(file, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?;
    }
    file.flush()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = std::env::args_os().nth(1) {
        return Ok(write_obj(Path::new(&path))?);
    }
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::PRIMARY
    };
    let instance = wgpu::Instance::new(descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err("mesh bake timing requires a hardware adapter".into());
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let geometry = stepped_block(42);
    let key = MeshMapKey {
        mesh_hash: geometry.content_hash(),
        extent: Extent::new(2048, 2048)?,
        settings: Default::default(),
        imports: Default::default(),
    };
    let mut cache = MeshBakeCache::default();
    let started = Instant::now();
    cache.bake(&device, &queue, key, &geometry, &Default::default(), |_| {
        true
    })?;
    println!(
        "{} ({:?}) | {} tris | 2048² | {} AO samples | {} px padding | {:.3} s",
        info.name,
        info.backend,
        geometry.triangle_parts.len(),
        key.settings.ao_samples,
        key.settings.padding,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
