//! GPU memory budget policy and the source quota derived from it.
#[path = "common/gpu_availability.rs"]
mod gpu_availability;

use texelith_gpu::{
    GpuConfig, MAX_BUDGET_BYTES, MIN_BUDGET_BYTES, MIN_SOURCE_BYTES, SourceQuota,
    adapter_memory_budget, budget_policy, budget_policy_for, parse_budget_override, resolve_budget,
    resolve_budget_for, source_quota,
};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

#[test]
fn unknown_adapter_memory_keeps_one_gib() {
    assert_eq!(budget_policy(None), GIB);
    assert_eq!(GpuConfig::default().budget_bytes, GIB);
}

#[test]
fn small_adapters_get_the_minimum() {
    assert_eq!(budget_policy(Some(2 * GIB)), MIN_BUDGET_BYTES);
    assert_eq!(budget_policy(Some(0)), MIN_BUDGET_BYTES);
    assert_eq!(budget_policy(Some(512 * MIB)), MIN_BUDGET_BYTES);
}

#[test]
fn sixteen_gib_adapter_gets_forty_five_percent() {
    let budget = budget_policy(Some(16 * GIB));
    assert_eq!(budget, 16 * GIB * 45 / 100);
    assert!(budget > 7 * GIB && budget < 8 * GIB);
    // A DXGI budget is a little below the card size; it still lands near 6.5 GiB.
    let dxgi = budget_policy(Some(14_800 * MIB));
    assert!(dxgi > 6 * GIB && dxgi < 7 * GIB, "{dxgi}");
}

#[test]
fn large_adapters_are_capped() {
    assert_eq!(budget_policy(Some(24 * GIB)), MAX_BUDGET_BYTES);
    assert_eq!(budget_policy(Some(64 * GIB)), MAX_BUDGET_BYTES);
    assert_eq!(budget_policy(Some(u64::MAX)), MAX_BUDGET_BYTES);
    assert_eq!(MAX_BUDGET_BYTES, 8 * GIB);
}

#[test]
fn integrated_gpus_get_a_quarter_capped_at_three_gib() {
    use wgpu::DeviceType::{DiscreteGpu, IntegratedGpu};
    assert_eq!(budget_policy_for(None, IntegratedGpu), GIB);
    assert_eq!(budget_policy_for(Some(2 * GIB), IntegratedGpu), GIB);
    assert_eq!(budget_policy_for(Some(8 * GIB), IntegratedGpu), 2 * GIB);
    assert_eq!(budget_policy_for(Some(12 * GIB), IntegratedGpu), 3 * GIB);
    assert_eq!(budget_policy_for(Some(64 * GIB), IntegratedGpu), 3 * GIB);
    assert_eq!(budget_policy_for(Some(u64::MAX), IntegratedGpu), 3 * GIB);
    // Discrete adapters are unchanged.
    assert_eq!(
        budget_policy_for(Some(16 * GIB), DiscreteGpu),
        budget_policy(Some(16 * GIB))
    );
    // The override still wins on integrated GPUs.
    assert_eq!(
        resolve_budget_for(Some(64 * GIB), IntegratedGpu, Some("6144")),
        6 * GIB
    );
    assert_eq!(
        resolve_budget_for(Some(64 * GIB), IntegratedGpu, None),
        3 * GIB
    );
}

#[test]
fn policy_is_monotonic() {
    let mut previous = 0;
    for gib in 0..=40 {
        let budget = budget_policy(Some(gib * GIB));
        assert!(budget >= previous);
        previous = budget;
    }
}

#[test]
fn override_wins_over_the_adapter() {
    assert_eq!(resolve_budget(Some(64 * GIB), Some("3072")), 3 * GIB);
    assert_eq!(resolve_budget(None, Some("3072")), 3 * GIB);
    // Explicit values are not clamped: they may go below the minimum or above the cap.
    assert_eq!(resolve_budget(Some(16 * GIB), Some("512")), 512 * MIB);
    assert_eq!(resolve_budget(Some(16 * GIB), Some(" 12288 ")), 12 * GIB);
}

#[test]
fn invalid_override_falls_back_to_the_policy() {
    for bad in [
        "",
        "0",
        "abc",
        "-5",
        "1.5",
        "99999999999999999999",
        "18446744073709551615",
    ] {
        assert_eq!(parse_budget_override(Some(bad)), None, "{bad:?}");
        assert_eq!(
            resolve_budget(Some(16 * GIB), Some(bad)),
            budget_policy(Some(16 * GIB)),
            "{bad:?}"
        );
    }
    assert_eq!(resolve_budget(None, None), GIB);
}

#[test]
fn source_quota_follows_the_budget() {
    // Budgets up to 1 GiB keep the original 128 MiB / 8 sources.
    for budget in [64 * 1024, 256 * MIB, GIB] {
        assert_eq!(
            source_quota(budget),
            SourceQuota {
                max_bytes: 128 * MIB,
                max_count: 8
            }
        );
    }
    assert_eq!(MIN_SOURCE_BYTES, 128 * MIB);
    let medium = source_quota(4 * GIB);
    assert_eq!(medium.max_bytes, 512 * MIB);
    assert_eq!(medium.max_count, 32);
    let large = source_quota(budget_policy(Some(16 * GIB)));
    assert!(large.max_bytes > 800 * MIB);
    // Eight distinct 4K RGBA photos (64 MiB each) fit on a 16 GiB card.
    assert!(large.max_bytes >= 8 * 64 * MIB && large.max_count >= 8);
    // The registry never takes more than an eighth of a budget above 1 GiB.
    for gib in 1..=8 {
        assert!(source_quota(gib * GIB).max_bytes <= gib * GIB / 8 + MIN_SOURCE_BYTES);
    }
    // Both limits are bounded and monotonic.
    assert_eq!(source_quota(u64::MAX).max_count, 64);
    assert!(source_quota(8 * GIB).max_count >= source_quota(4 * GIB).max_count);
}

#[test]
fn detected_adapter_budget_is_usable() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let backends = if cfg!(target_os = "windows") {
        wgpu::Backends::DX12
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    };
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = pollster::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .find(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
        .expect("probe found a hardware adapter");
    let info = adapter.get_info();
    let detected = adapter_memory_budget(&adapter);
    eprintln!(
        "{} ({:?}): detected budget {detected:?}",
        info.name, info.backend
    );
    match detected {
        Some(bytes) => {
            assert!(bytes > 0);
            if info.device_type == wgpu::DeviceType::DiscreteGpu {
                assert!(bytes >= GIB, "discrete adapter reports {bytes} bytes");
            }
        }
        // Metal and other backends are best-effort and may report nothing.
        None => assert!(
            matches!(
                info.backend,
                wgpu::Backend::Metal | wgpu::Backend::Gl | wgpu::Backend::Noop
            ) || cfg!(target_vendor = "apple")
        ),
    }
    let config = GpuConfig::for_adapter(&adapter);
    assert!(
        config.budget_bytes >= MIN_BUDGET_BYTES || std::env::var("TEXELITH_GPU_BUDGET_MB").is_ok()
    );
}
