#![allow(clippy::duplicate_mod, dead_code)]

#[path = "../common/gpu_availability.rs"]
mod gpu_availability;

#[path = "../bc5_export.rs"]
mod bc5_export;
#[path = "../benchmark_report_contract.rs"]
mod benchmark_report_contract;
#[path = "../cache_contract.rs"]
mod cache_contract;
#[path = "../cpu_oracles.rs"]
mod cpu_oracles;
#[path = "../curvature_maps.rs"]
mod curvature_maps;
#[path = "../daily_loop.rs"]
mod daily_loop;
#[path = "../decal_layer.rs"]
mod decal_layer;
#[path = "../detail_channels.rs"]
mod detail_channels;
#[path = "../environment_lighting.rs"]
mod environment_lighting;
#[path = "../height_ambient_occlusion.rs"]
mod height_ambient_occlusion;
#[path = "../height_preprocessing.rs"]
mod height_preprocessing;
#[path = "../histogram_seamless.rs"]
mod histogram_seamless;
#[path = "../immutable_export_readback.rs"]
mod immutable_export_readback;
#[path = "../layer_blend_modes.rs"]
mod layer_blend_modes;
#[path = "../material_cache_reuse.rs"]
mod material_cache_reuse;
#[path = "../material_layer.rs"]
mod material_layer;
#[path = "../material_worker_pyramid.rs"]
mod material_worker_pyramid;
#[path = "../memory_budget.rs"]
mod memory_budget;
#[path = "../mesh_maps.rs"]
mod mesh_maps;
#[path = "../metallic_map.rs"]
mod metallic_map;
#[path = "../mvp_t141.rs"]
mod mvp_t141;
#[path = "../mvp_t152.rs"]
mod mvp_t152;
#[path = "../normal_generation.rs"]
mod normal_generation;
#[path = "../paint_layer.rs"]
mod paint_layer;
#[path = "../paint_mask_pipeline.rs"]
mod paint_mask_pipeline;
#[path = "../parallax_occlusion.rs"]
mod parallax_occlusion;
#[path = "../pbr_shading.rs"]
mod pbr_shading;
#[path = "../poisson_operators.rs"]
mod poisson_operators;
#[path = "../poisson_solver.rs"]
mod poisson_solver;
#[path = "../pool_contract.rs"]
mod pool_contract;
#[path = "../preview_mesh.rs"]
mod preview_mesh;
#[path = "../production_parameters.rs"]
mod production_parameters;
#[path = "../rectangular_plane.rs"]
mod rectangular_plane;
#[path = "../roughness_map.rs"]
mod roughness_map;
#[path = "../scheduler_contract.rs"]
mod scheduler_contract;
#[path = "../scheduler_reservations.rs"]
mod scheduler_reservations;
#[path = "../seam_heatmap.rs"]
mod seam_heatmap;
#[path = "../seamless_materials.rs"]
mod seamless_materials;
#[path = "../shader_readiness.rs"]
mod shader_readiness;
#[path = "../shared_device_contract.rs"]
mod shared_device_contract;
#[path = "../smart_mask.rs"]
mod smart_mask;
#[path = "../source_pinning.rs"]
mod source_pinning;
#[path = "../splat_seamless.rs"]
mod splat_seamless;
#[path = "../viewport_displacement.rs"]
mod viewport_displacement;
#[path = "../viewport_tiling.rs"]
mod viewport_tiling;
#[path = "../viewport_tonemapping.rs"]
mod viewport_tonemapping;
#[path = "../white_balance.rs"]
mod white_balance;
#[path = "../worker_api_contract.rs"]
mod worker_api_contract;
#[path = "../worker_regressions.rs"]
mod worker_regressions;
