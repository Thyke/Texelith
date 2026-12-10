//! Backing handles shared by all users of an admission ledger, and the GPU
//! memory budget policy that sizes that ledger.
use crate::{PreparedPass, pool::AllocationId};
use std::collections::HashMap;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// Budget used when the adapter reports nothing, and the floor of the policy.
pub const MIN_BUDGET_BYTES: u64 = GIB;
/// Ceiling of the automatic budget; larger values need the explicit override.
pub const MAX_BUDGET_BYTES: u64 = 8 * GIB;
/// Share of the reported adapter memory the evaluation pool may admit. The rest
/// stays with the viewport swapchain, display textures, driver allocations that
/// the pool does not see, and other applications; 45% leaves more than half of
/// the card free while still admitting ~7 GiB on a 16 GiB card.
pub const BUDGET_PERCENT: u64 = 45;
/// Integrated GPUs share system memory with the OS and every other app, so
/// they get a smaller share and a lower ceiling.
pub const INTEGRATED_BUDGET_PERCENT: u64 = 25;
pub const INTEGRATED_MAX_BUDGET_BYTES: u64 = 3 * GIB;
/// Environment override: pool budget in MiB. Wins over the adapter query.
pub const BUDGET_ENV: &str = "TEXELITH_GPU_BUDGET_MB";
/// A resident source registry always admits at least this many raw bytes.
pub const MIN_SOURCE_BYTES: u64 = 128 * MIB;
/// One resident source is sized as a 2K RGBA8 photo when deriving a count limit.
const SOURCE_COUNT_UNIT_BYTES: u64 = 16 * MIB;
const MIN_SOURCE_COUNT: usize = 8;
const MAX_SOURCE_COUNT: usize = 64;

fn percent_of(bytes: u64, percent: u64) -> u64 {
    (u128::from(bytes) * u128::from(percent) / 100) as u64
}

/// Automatic budget for an adapter that reports `reported` bytes of memory
/// (`None` when unknown): 45% of it, clamped to 1..=8 GiB.
pub fn budget_policy(reported: Option<u64>) -> u64 {
    match reported {
        None => MIN_BUDGET_BYTES,
        Some(bytes) => percent_of(bytes, BUDGET_PERCENT).clamp(MIN_BUDGET_BYTES, MAX_BUDGET_BYTES),
    }
}

/// Like [`budget_policy`], but integrated GPUs (shared memory) get 25% of the
/// reported budget, capped at 3 GiB and never below the 1 GiB minimum.
pub fn budget_policy_for(reported: Option<u64>, device_type: wgpu::DeviceType) -> u64 {
    match (reported, device_type) {
        (Some(bytes), wgpu::DeviceType::IntegratedGpu) => {
            percent_of(bytes, INTEGRATED_BUDGET_PERCENT)
                .clamp(MIN_BUDGET_BYTES, INTEGRATED_MAX_BUDGET_BYTES)
        }
        _ => budget_policy(reported),
    }
}

/// Parses the override value (MiB). Empty, non-numeric, zero or overflowing
/// values are ignored.
pub fn parse_budget_override(value: Option<&str>) -> Option<u64> {
    let mib: u64 = value?.trim().parse().ok()?;
    if mib == 0 {
        return None;
    }
    mib.checked_mul(MIB)
}

/// The override, when present and valid, wins over the adapter-derived policy.
pub fn resolve_budget(reported: Option<u64>, override_mib: Option<&str>) -> u64 {
    parse_budget_override(override_mib).unwrap_or_else(|| budget_policy(reported))
}

/// [`resolve_budget`] with the device-type aware policy.
pub fn resolve_budget_for(
    reported: Option<u64>,
    device_type: wgpu::DeviceType,
    override_mib: Option<&str>,
) -> u64 {
    parse_budget_override(override_mib).unwrap_or_else(|| budget_policy_for(reported, device_type))
}

/// Limits of the content-addressed resident source registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceQuota {
    pub max_bytes: u64,
    pub max_count: usize,
}

/// Sources get an eighth of the pool (never less than the original 128 MiB /
/// 8 sources), so budgets up to 1 GiB behave exactly as before and the rest of
/// the pool stays available to evaluation.
pub fn source_quota(budget_bytes: u64) -> SourceQuota {
    let max_bytes = (budget_bytes / 8).max(MIN_SOURCE_BYTES);
    let max_count = usize::try_from(max_bytes / SOURCE_COUNT_UNIT_BYTES)
        .unwrap_or(MAX_SOURCE_COUNT)
        .clamp(MIN_SOURCE_COUNT, MAX_SOURCE_COUNT);
    SourceQuota {
        max_bytes,
        max_count,
    }
}

/// Best-effort adapter memory in bytes, `None` when no backend can tell.
///
/// - DX12: `IDXGIAdapter3::QueryVideoMemoryInfo` budget of the local segment
///   group (the OS grant for this process, already net of reservations).
/// - Vulkan: largest `DEVICE_LOCAL` heap size (static capacity; the
///   `VK_EXT_memory_budget` live budget would need a direct `ash` dependency).
/// - Metal and others: unknown (`None`).
pub fn adapter_memory_budget(adapter: &wgpu::Adapter) -> Option<u64> {
    #[cfg(target_os = "windows")]
    if let Some(bytes) = dx12_budget(adapter) {
        return Some(bytes);
    }
    #[cfg(not(any(target_arch = "wasm32", target_vendor = "apple")))]
    if let Some(bytes) = vulkan_budget(adapter) {
        return Some(bytes);
    }
    let _ = adapter;
    None
}

#[cfg(target_os = "windows")]
fn dx12_budget(adapter: &wgpu::Adapter) -> Option<u64> {
    // SAFETY: the guard is dropped before returning and nothing is destroyed.
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Dx12>() }?;
    // `Default` of the segment group is DXGI_MEMORY_SEGMENT_GROUP_LOCAL (0),
    // which avoids a direct dependency on the `windows` crate to name it.
    let info = hal
        .raw_adapter()
        .query_video_memory_info(Default::default())
        .ok()?;
    (info.Budget > 0).then_some(info.Budget)
}

#[cfg(not(any(target_arch = "wasm32", target_vendor = "apple")))]
fn vulkan_budget(adapter: &wgpu::Adapter) -> Option<u64> {
    // SAFETY: read-only physical device query; the guard is dropped on return.
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }?;
    let instance = hal.shared_instance().raw_instance();
    let properties =
        unsafe { instance.get_physical_device_memory_properties(hal.raw_physical_device()) };
    let heaps = &properties.memory_heaps[..properties.memory_heap_count as usize];
    // VK_MEMORY_HEAP_DEVICE_LOCAL_BIT is 0x1. Resizable-BAR cards expose a second,
    // aliasing device-local heap, so take the largest instead of summing.
    heaps
        .iter()
        .filter(|heap| heap.flags.as_raw() & 1 != 0)
        .map(|heap| heap.size)
        .max()
        .filter(|bytes| *bytes > 0)
}

#[derive(Clone)]
pub(crate) enum Resource {
    Texture {
        texture: wgpu::Texture,
        view: wgpu::TextureView,
    },
    Buffer(wgpu::Buffer),
    Staging,
}

impl Resource {
    pub(crate) fn texture(&self) -> &wgpu::Texture {
        match self {
            Self::Texture { texture, .. } => texture,
            _ => unreachable!("texture plan"),
        }
    }

    pub(crate) fn buffer(&self) -> &wgpu::Buffer {
        match self {
            Self::Buffer(buffer) => buffer,
            _ => unreachable!("buffer plan"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BindingKey {
    pub input: AllocationId,
    pub output: AllocationId,
    pub uniform: AllocationId,
    pub weights: Option<AllocationId>,
    pub pipeline: usize,
    pub source_width: u32,
    pub source_height: u32,
}

#[derive(Clone, Default)]
pub(crate) struct BackingResources {
    pub resources: HashMap<AllocationId, Resource>,
    pub bindings: HashMap<BindingKey, PreparedPass>,
    pub preview_bindings: HashMap<[AllocationId; 12], crate::viewport_shared::PreparedPreview>,
    // T-065 includes admitted vertex/index buffers in the binding lifetime key.
    pub pbr_bindings: HashMap<[AllocationId; 14], crate::viewport_shared::PreparedPreview>,
    // T-067 includes every environment payload in the backing lifetime key.
    pub ibl_bindings: HashMap<[AllocationId; 17], crate::viewport_shared::PreparedPreview>,
}
