use super::{assets::*, display_settings::DisplaySettings, *};
use crate::{
    command_adapter::UiAction, controls::Controls, display::NativePreview,
    input_locale::labels::text as input_text,
};
use std::{sync::Arc, time::Instant};
use texelith_core::*;
use texelith_gpu::viewport_resources::DepthPicker;
use texelith_gpu::{viewport_shared::PreviewContent, *};

pub fn material_request(
    snapshot: EvaluationSnapshot,
    map: MapKind,
    id: u64,
    lit: bool,
    view: &ViewState,
) -> Result<MaterialRequest, String> {
    let all = snapshot
        .graph
        .material_outputs()
        .ok_or("Material graph required")?;
    let selected = snapshot.graph.selected_output_ref();
    let outputs = if map == MapKind::Mask
        && selected.port == OutputPort::Mask
        && all.get(&map) != Some(&selected)
    {
        let mut outputs = MaterialOutputs::from([(map, selected)]);
        if lit
            && let Some(&height) = all.get(&MapKind::Height)
            && view.maps.get(&MapKind::Height).is_none_or(|m| m.visible)
        {
            outputs.insert(MapKind::Height, height);
        }
        outputs
    } else {
        all.iter()
            .filter(|(kind, _)| {
                (if lit {
                    viewport_shared::MATERIAL_MAPS.contains(kind)
                } else {
                    **kind == map
                }) && view.maps.get(kind).is_none_or(|m| m.visible)
            })
            .map(|(k, v)| (*k, *v))
            .collect::<MaterialOutputs>()
    };
    if outputs.is_empty() {
        return Err("Selected map is hidden or unavailable".into());
    }
    let extent = snapshot
        .graph
        .material_output_extent(*outputs.values().next().unwrap())
        .map_err(|e| e.to_string())?;
    Ok(MaterialRequest {
        job_id: JobId(id),
        request_id: id,
        snapshot: Arc::new(snapshot),
        outputs,
        extent: compare_extent(extent),
        quality: Quality::Proxy,
    })
}

/// The diagnostic blend weight of one material layer, shown as the Mask map.
pub(crate) fn blend_request(
    snapshot: EvaluationSnapshot,
    layer: NodeId,
    id: u64,
) -> Result<MaterialRequest, String> {
    let output = OutputRef {
        node: layer,
        port: OutputPort::BlendMask,
    };
    let extent = snapshot
        .graph
        .material_output_extent(output)
        .map_err(|e| e.to_string())?;
    Ok(MaterialRequest {
        job_id: JobId(id),
        request_id: id,
        snapshot: Arc::new(snapshot),
        outputs: [(MapKind::Mask, output)].into(),
        extent: compare_extent(extent),
        quality: Quality::Proxy,
    })
}

enum Pending {
    Material { id: u64, side: Side },
    Preview { id: u64, side: Side },
}
pub(crate) struct Viewport {
    gpu: Arc<GpuWorker>,
    assets: Assets,
    asset_id: u64,
    waiting_asset: bool,
    loading_mesh_name: Option<String>,
    custom: Option<Arc<MeshData>>,
    bound_model: Option<[u8; 32]>,
    environment: Arc<ibl::Environment>,
    environment_name: String,
    repaint: Option<egui::Context>,
    environment_enabled: bool,
    environment_exposure: f32,
    environment_rotation: f32,
    background_visible: bool,
    background_blur: f32,
    display: DisplaySettings,
    shadow_resolution: pbr::ShadowResolution,
    checker: bool,
    inspect: Option<MapKind>,
    depth_picker: Option<DepthPicker>,
    key: Vec<u8>,
    material_key: Vec<u8>,
    materials: Vec<(Vec<u8>, Arc<CompletedMaterial>)>,
    started: Option<Instant>,
    frame_ms: std::collections::VecDeque<f32>,
    pub material_requests: u64,
    identity: u64,
    pending: Option<Pending>,
    candidates: PairCache<CompletedPreview>,
    ready: Option<(CompletedPreview, Option<CompletedPreview>)>,
    shown: Option<(Arc<NativePreview>, Option<NativePreview>)>,
    ready_projection: Option<([u8; 32], ProjectionCamera)>,
    shown_projection: Option<([u8; 32], ProjectionCamera)>,
    /// Material extent of the requested, ready and shown frames. The Plane
    /// takes its aspect from it, so picks use the geometry that was drawn.
    pending_material_extent: Option<Extent>,
    ready_material_extent: Option<Extent>,
    shown_material_extent: Option<Extent>,
    pending_model_hash: Option<[u8; 32]>,
    recipes: Vec<(Side, EvaluationSnapshot)>,
    view: ViewState,
    map: MapKind,
    mask_view: bool,
    /// The material layer whose blend weight replaces the map (Mix's blend eye).
    blend_layer: Option<NodeId>,
    split_view: bool,
    quality: Quality,
    extent: Extent,
    exposure: f32,
    /// The Material module's PBR validator overlay on the lit material.
    validate: bool,
    pub status: String,
    asset_status: String,
    pub error: Option<String>,
    pub publications: u64,
}
impl Viewport {
    pub fn new(gpu: Arc<GpuWorker>) -> Self {
        Self {
            gpu,
            assets: Assets::new(),
            asset_id: 0,
            waiting_asset: false,
            loading_mesh_name: None,
            custom: None,
            bound_model: None,
            environment: Arc::new(ibl::Environment::procedural()),
            environment_name: super::labels::text("sky"),
            repaint: None,
            environment_enabled: true,
            environment_exposure: 0.,
            environment_rotation: 0.,
            background_visible: true,
            background_blur: super::DEFAULT_BACKGROUND_BLUR,
            display: DisplaySettings::default(),
            shadow_resolution: pbr::ShadowResolution::default(),
            checker: false,
            inspect: None,
            depth_picker: None,
            key: Vec::new(),
            material_key: Vec::new(),
            materials: Vec::new(),
            started: None,
            frame_ms: std::collections::VecDeque::new(),
            material_requests: 0,
            identity: 0,
            pending: None,
            candidates: PairCache::default(),
            ready: None,
            shown: None,
            ready_projection: None,
            shown_projection: None,
            pending_material_extent: None,
            ready_material_extent: None,
            shown_material_extent: None,
            pending_model_hash: None,
            recipes: Vec::new(),
            view: ViewState::default(),
            map: MapKind::Normal,
            mask_view: false,
            blend_layer: None,
            split_view: false,
            quality: Quality::Proxy,
            extent: Extent {
                width: 1024,
                height: 768,
            },
            exposure: 0.,
            validate: false,
            status: String::new(),
            asset_status: String::new(),
            error: None,
            publications: 0,
        }
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some() || !self.recipes.is_empty()
    }
    /// The newest material the viewport rendered from, for the PBR validator.
    pub(crate) fn latest_material(&self) -> Option<Arc<CompletedMaterial>> {
        self.materials.last().map(|(_, material)| material.clone())
    }
    #[cfg(any(test, feature = "harness"))]
    pub fn engaged(&self) -> bool {
        !self.key.is_empty()
    }
    #[cfg(any(test, feature = "harness"))]
    pub fn settled(&self) -> bool {
        self.shown.is_some() && !self.busy() && !self.waiting_asset && self.error.is_none()
    }
    pub fn suspended(&mut self) {
        self.key.clear();
        self.materials.clear();
        self.material_key.clear();
        self.pending = None;
        self.recipes.clear();
        self.ready = None;
        self.candidates.begin(self.identity);
    }
    pub fn tick_assets(&mut self, c: &mut Controls) {
        if let Some(model) = &c.projects.model {
            if self.bound_model != Some(model.hash) {
                self.bound_model = Some(model.hash);
                self.custom = Some(Arc::new(model.geometry.mesh.clone()));
                c.preview.revision += 1;
                self.error = None;
            }
        } else if self.bound_model.take().is_some() {
            self.custom = None;
        }
        if let Some(load) = c.preview.pending.take() {
            let id = self.asset_id + 1;
            let mesh_name = match &load {
                Load::Mesh(path) => Some(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
                _ => None,
            };
            match self.assets.request(id, load) {
                Ok(()) => {
                    if mesh_name.is_some() {
                        c.preview.mesh_error = None;
                    }
                    self.loading_mesh_name = mesh_name;
                    self.asset_id = id;
                    self.waiting_asset = true;
                    self.status = "Loading viewport asset; previous frame retained".into();
                }
                Err(load) => c.preview.pending = Some(load),
            }
        }
        while let Ok((id, result)) = self.assets.recv.try_recv() {
            if id != self.asset_id {
                continue;
            }
            self.waiting_asset = false;
            match result {
                Ok(Loaded::Mesh(mesh)) => {
                    self.custom = Some(mesh);
                    c.mesh_loaded(
                        OpaqueLocator(format!("mesh-{id}")),
                        self.loading_mesh_name.take().unwrap_or_default(),
                    );
                    self.error = None;
                    self.asset_status.clear();
                }
                Ok(Loaded::Hdr(env, name)) => {
                    self.environment = env;
                    self.environment_name = name;
                    c.preview.environment_enabled = true;
                    c.preview.background_visible = true;
                    let mut light = c.session().view_state().light.clone();
                    light.environment = Some(OpaqueLocator(format!("environment-{id}")));
                    c.action(UiAction::Request(CommandRequest::SetLight { light }));
                    self.error = None;
                    self.asset_status.clear();
                }
                Err(LoadError::MissingUvSetZero) => {
                    self.loading_mesh_name = None;
                    c.preview.mesh_error = Some(input_text("mesh-missing-uv"));
                }
                Err(LoadError::Detail(detail)) => {
                    if self.loading_mesh_name.take().is_some() {
                        c.preview.mesh_error =
                            Some(format!("{} {detail}", input_text("mesh-load-failed")));
                    } else {
                        self.asset_status =
                            format!("Asset load failed: {detail}. Previous frame retained.");
                    }
                }
            }
            c.preview.revision += 1;
        }
    }
    pub fn tick(&mut self, c: &Controls) {
        if self.waiting_asset {
            return;
        }
        let Some(snapshot) = c.session().snapshot() else {
            return;
        };
        let view = requested_view(c);
        let key = self.intent_key(c, &view, snapshot.generation);
        // Finish the in-flight frame before adopting the latest input. Replacing
        // every request during a drag can cancel all frames before publication.
        if key != self.key && !self.busy() {
            self.key = key;
            self.identity += 1;
            self.pending = None;
            self.ready = None;
            self.ready_projection = None;
            self.candidates.begin(self.identity);
            self.recipes.clear();
            self.error = None;
            let flat_mask = flat_mask_view(c);
            self.inspect = inspect_map(c);
            self.blend_layer = c.blend_view.filter(|_| flat_mask);
            self.map = if self.blend_layer.is_some() {
                MapKind::Mask
            } else if let Some(map) = self.inspect.filter(|_| !flat_mask) {
                map
            } else if c.model_preview_active() && !flat_mask {
                MapKind::Albedo
            } else {
                snapshot.graph.selected_output_ref().port.map_kind()
            };
            self.mask_view = flat_mask;
            self.view = view;
            self.display = c.library.settings.viewport.clone();
            self.shadow_resolution = requested_shadow_resolution(c);
            self.checker = c.mix_needs_material();
            self.split_view = c.preview.split_view && self.view.mode == ViewMode::ThreeD;
            // Stored A/B comparisons retain ADR 0008's bounded proxy recipes.
            // Live 3D and the studio map/lit split settle after a gesture.
            self.quality = if self.view.capture_a.is_some() && !self.split_view {
                Quality::Proxy
            } else {
                c.render_quality
            };
            self.exposure = c.preview.exposure;
            self.validate = c.validate && c.active == crate::controls::DocumentFamily::Material;
            self.environment_enabled =
                c.preview.environment_enabled && c.preview.environment_intensity > 0.;
            self.environment_exposure = c.preview.environment_intensity.max(0.000001).log2();
            self.environment_rotation = c.preview.environment_rotation.to_radians();
            self.background_visible = c.preview.background_visible;
            self.background_blur = c.preview.background_blur;
            if self.split_view {
                self.recipes.push((Side::B, snapshot.clone()));
                self.recipes.push((Side::A, snapshot));
            } else if let Some(a) = c
                .session()
                .captured_a()
                .filter(|_| self.view.capture_a.is_some())
            {
                self.recipes.push((
                    Side::B,
                    c.session()
                        .captured_b()
                        .cloned()
                        .unwrap_or_else(|| snapshot.clone()),
                ));
                self.recipes.push((Side::A, a.clone()));
            } else {
                self.recipes.push((Side::B, snapshot));
            }
        }
        if let Some(bundle) = self.gpu.try_latest_material()
            && let Some(Pending::Material { id, side }) = self.pending
            && bundle.request_id == id
        {
            let bundle = Arc::new(bundle);
            if self.materials.len() == 2 {
                self.materials.remove(0);
            }
            self.materials
                .push((self.material_key.clone(), bundle.clone()));
            self.request_frame(bundle, id, side);
        }
        if let Some(frame) = self.gpu.try_latest_preview()
            && let Some(Pending::Preview { id, side }) = self.pending
            && frame.request_id == id
        {
            self.pending = None;
            if let Some(started) = self.started.take() {
                if self.frame_ms.len() == 240 {
                    self.frame_ms.pop_front();
                }
                self.frame_ms
                    .push_back(started.elapsed().as_secs_f32() * 1000.);
            }
            self.ready_material_extent = self.pending_material_extent;
            if self.view.capture_a.is_some() || self.split_view {
                self.candidates.insert(side, self.identity, frame);
                if let Some((a, b)) = self.candidates.take() {
                    self.ready = Some((a, Some(b)));
                }
            } else {
                self.ready_projection = self
                    .pending_model_hash
                    .take()
                    .filter(|_| self.view.mode == ViewMode::ThreeD && !self.mask_view)
                    .and_then(|hash| frame.depth.as_ref().map(|depth| (hash, depth.projection())));
                self.ready = Some((frame, None));
            }
            if self.ready.is_some() {
                self.publications += 1;
                self.status = format!("Ready | shared GPU | material {:?}", self.quality);
                if let Some(ctx) = &self.repaint {
                    ctx.request_repaint();
                }
            }
        }
        if self.pending.is_none()
            && let Some((side, snapshot)) = self.recipes.pop()
        {
            static NEXT_REQUEST: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(1_000_001);
            let request_id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let map = self.map;
            let mut request_view = self.view.clone();
            if (self.split_view && side == Side::A) || self.inspect == Some(map) {
                // A hidden channel still has a neutral 2D pane; the lit pane
                // independently omits its contribution via the original view.
                request_view.maps.entry(map).or_default().visible = true;
            }
            let result = if let Some(layer) = self.blend_layer {
                blend_request(snapshot, layer, request_id)
            } else {
                material_request(
                    snapshot,
                    map,
                    request_id,
                    self.renders_geometry(side),
                    &request_view,
                )
            };
            match result {
                Ok(mut request) => {
                    if self.quality == Quality::Full {
                        request.extent = request
                            .snapshot
                            .graph
                            .material_output_extent(*request.outputs.values().next().unwrap())
                            .expect("validated material output");
                        request.quality = Quality::Full;
                    }
                    let key = serde_json::to_vec(&(
                        &request.snapshot.graph,
                        request.snapshot.generation,
                        &request.outputs,
                        request.extent,
                        request.quality == Quality::Full,
                    ))
                    .expect("material key");
                    if let Some(bundle) = self
                        .materials
                        .iter()
                        .find(|(cached, _)| *cached == key)
                        .map(|(_, bundle)| bundle.clone())
                    {
                        self.request_frame(bundle, request_id, side);
                    } else {
                        // Keep at most the other A/B side across recipe changes.
                        if self.view.capture_a.is_none() && !self.split_view {
                            self.materials.clear();
                        } else if self.materials.len() == 2 {
                            self.materials.remove(0);
                        }
                        self.material_key = key;
                        match self.gpu.request_material(request) {
                            Ok(()) => {
                                self.material_requests += 1;
                                self.pending = Some(Pending::Material {
                                    id: request_id,
                                    side,
                                });
                                self.status = "Preparing material; previous frame retained".into();
                            }
                            Err(e) => self.fail(e.to_string()),
                        }
                    }
                }
                Err(e) => self.fail(e),
            }
        }
    }
    fn request_frame(&mut self, bundle: Arc<CompletedMaterial>, id: u64, side: Side) {
        let settings = pbr::PbrSettings {
            exposure: self.exposure,
            tone_mapping: self.display.tone_mapping,
            display_exposure: self.display.exposure(),
            validate: self.validate,
            environment_rotation: self.environment_rotation,
            background_visible: self.background_visible,
            background_blur: self.background_blur,
            background: self.display.background,
            background_color: self.display.flat_color,
            vertical_fov: self.display.vertical_fov(),
            anti_aliasing: self.display.anti_aliasing,
            grid: self.display.grid,
            checker: self.checker,
            pick_depth: true,
            shadow_resolution: self.shadow_resolution,
            shadow_softness: self.display.shadow_softness(),
            shadow_strength: self.display.shadow_strength(),
            inspect: self.inspect,
            ..Default::default()
        };
        let content = if self.checker && !self.renders_geometry(side) {
            PreviewContent::Checker
        } else if !self.renders_geometry(side) {
            PreviewContent::Map {
                map: self.map,
                tiles: self.view.tiles,
                convention: bundle.normal_convention,
            }
        } else if matches!(self.view.mesh, PreviewMesh::Custom(_)) {
            let Some(mesh) = self.custom.clone() else {
                self.fail("Custom mesh is not loaded".into());
                return;
            };
            PreviewContent::Mesh {
                settings,
                mesh,
                environment: self.environment_enabled.then(|| self.environment.clone()),
                exposure: self.environment_exposure,
            }
        } else if self.environment_enabled {
            PreviewContent::Ibl {
                settings,
                environment: self.environment.clone(),
                exposure: self.environment_exposure,
            }
        } else {
            PreviewContent::Pbr(settings)
        };
        let mut view = self.view.clone();
        if self.split_view && side == Side::A {
            view.mode = ViewMode::TwoD;
        }
        self.pending_model_hash = matches!(content, PreviewContent::Mesh { .. })
            .then_some(self.bound_model)
            .flatten();
        self.pending_material_extent = Some(bundle.extent);
        let request = PreviewRequest {
            job_id: bundle.job_id,
            generation: bundle.generation,
            request_id: id,
            material: bundle,
            extent: if self.view.capture_a.is_some() || self.split_view {
                compare_extent(self.extent)
            } else {
                self.extent
            },
            view,
            content,
        };
        match self.gpu.request_retained_preview(request) {
            Ok(()) => {
                self.started = Some(Instant::now());
                self.pending = Some(Pending::Preview { id, side });
                self.status = "Rendering; previous frame retained".into();
            }
            Err(e) => self.fail(e.to_string()),
        }
    }
    fn renders_geometry(&self, side: Side) -> bool {
        !self.mask_view
            && self.view.mode == ViewMode::ThreeD
            && !(self.split_view && side == Side::A)
            && (self.split_view || self.inspect.is_none_or(carries_geometry))
    }

    fn intent_key(&self, c: &Controls, view: &ViewState, generation: u64) -> Vec<u8> {
        serde_json::to_vec(&(
            &view,
            generation,
            c.render_revision,
            c.preview.revision,
            c.preview.split_view,
            c.blend_view,
            flat_mask_view(c),
            inspect_map(c),
            c.mix_needs_material(),
            &c.library.settings.viewport,
            requested_shadow_resolution(c),
            self.extent,
            c.preview.exposure,
            c.validate,
            (
                c.preview.environment_enabled,
                c.preview.environment_rotation,
                c.preview.environment_intensity,
                c.preview.background_visible,
                c.preview.background_blur,
            ),
        ))
        .expect("finite view")
    }
    pub(crate) fn needs_frame(&self, c: &Controls) -> bool {
        self.busy()
            || self.ready.is_some()
            || self.waiting_asset
            || c.preview.pending.is_some()
            || c.session().snapshot().is_some_and(|snapshot| {
                self.key != self.intent_key(c, &requested_view(c), snapshot.generation)
            })
    }
    #[cfg(any(test, feature = "harness"))]
    pub(crate) fn set_extent(&mut self, extent: Extent) {
        self.extent = extent;
    }
    pub(crate) fn p95_ms(&self) -> f32 {
        let mut samples: Vec<_> = self.frame_ms.iter().copied().collect();
        samples.sort_by(f32::total_cmp);
        samples
            .get((samples.len() * 95).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or(0.)
    }
    pub fn fail(&mut self, e: String) {
        self.status = e.clone();
        self.error = Some(e);
        self.pending = None;
        self.recipes.clear();
    }
    pub fn show(&mut self, ui: &mut egui::Ui, c: &mut Controls, state: &egui_wgpu::RenderState) {
        self.repaint = Some(ui.ctx().clone());
        if let Some((a, b)) = self.ready.take() {
            self.shown_projection = self.ready_projection.take();
            self.shown_material_extent = self.ready_material_extent;
            let a = Arc::new(NativePreview::new(state.clone(), a));
            self.shown = Some((a, b.map(|b| NativePreview::new(state.clone(), b))));
            ui.ctx().request_repaint();
        }
        c.workspace.status.clone_from(&self.status);
        c.workspace.busy = self.busy() || self.waiting_asset;
        if !self.asset_status.is_empty() {
            c.workspace.status.clone_from(&self.asset_status);
        }
        if c.preview.timings {
            c.workspace
                .status
                .push_str(&format!(" | p95 {:.2} ms", self.p95_ms()));
        }
        let canvas = ui.available_rect_before_wrap();
        let mut available = ui.available_size().max(egui::vec2(1., 1.));
        let model = c.viewing_bound_model();
        let split = c.preview.split_view && c.session().view_state().mode == ViewMode::ThreeD;
        let flat = flat_mask_view(c)
            || c.session().view_state().mode == ViewMode::TwoD
            || (!split && inspect_map(c).is_some_and(|map| !carries_geometry(map)));
        if flat
            && !split
            && let Some(snapshot) = c.session().snapshot()
            && let Ok(source) = snapshot
                .graph
                .material_output_extent(snapshot.graph.selected_output_ref())
        {
            let size = egui::vec2(source.width as f32, source.height as f32);
            available = size * (available.x / size.x).min(available.y / size.y);
        }
        if split {
            available.x = ((available.x - crate::theme::SM) * 0.5).max(1.);
        }
        let pixels = available * ui.ctx().pixels_per_point();
        c.preview.aspect = pixels.x / pixels.y.max(1.);
        if c.preview.fit_pending && !flat {
            c.preview.fit_pending = false;
            c.preview.navigation = Default::default();
            let mut camera = c.framed_camera();
            if model {
                camera.distance *= 1.22;
            }
            c.action(UiAction::Request(CommandRequest::SetCamera { camera }));
        }
        let extent = Extent {
            width: pixels.x.max(1.) as u32,
            height: pixels.y.max(1.) as u32,
        };
        if model && !flat {
            c.workspace.mix.model.paint_viewport = Some(extent);
        }
        let total = if split {
            egui::vec2(available.x * 2. + crate::theme::SM, available.y)
        } else {
            available
        };
        let (allocated, response) = ui.allocate_exact_size(
            if model { canvas.size() } else { total },
            if split {
                egui::Sense::hover()
            } else {
                egui::Sense::click_and_drag()
            },
        );
        let rect = if model && flat {
            egui::Rect::from_center_size(allocated.center(), total)
        } else {
            allocated
        };
        ui.painter().rect_filled(rect, 0., crate::theme::BACKGROUND);
        if let Some((a, b)) = &self.shown {
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
            if split {
                let left = egui::Rect::from_min_size(rect.min, available);
                let right = egui::Rect::from_min_size(
                    rect.min + egui::vec2(available.x + crate::theme::SM, 0.),
                    available,
                );
                if let Some(b) = b {
                    let source = c.session().snapshot().and_then(|s| {
                        s.graph
                            .material_output_extent(s.graph.selected_output_ref())
                            .ok()
                    });
                    let size =
                        source.map_or(left.size(), |e| egui::vec2(e.width as f32, e.height as f32));
                    let fitted = size * (left.width() / size.x).min(left.height() / size.y);
                    let map_rect =
                        c.map_canvas_rect(egui::Rect::from_center_size(left.center(), fitted));
                    if !self.mask_view
                        && c.session()
                            .view_state()
                            .maps
                            .get(&self.map)
                            .is_some_and(|m| !m.visible)
                    {
                        ui.painter().rect_filled(
                            left,
                            0.,
                            crate::workspace::neutral_preview(self.map),
                        );
                    } else {
                        a.paint(ui, map_rect, uv, left);
                    }
                    let clip = ui.clip_rect();
                    ui.set_clip_rect(left.intersect(clip));
                    c.viewport_gestures(ui, map_rect);
                    ui.set_clip_rect(clip);
                    let right_image = if self.mask_view {
                        egui::Rect::from_center_size(right.center(), fitted)
                    } else {
                        right
                    };
                    b.paint(ui, right_image, uv, right);
                } else {
                    a.paint(ui, right, uv, right);
                }
            } else if let Some(b) = b {
                let x = egui::lerp(rect.x_range(), c.session().view_state().split_fraction);
                a.paint(
                    ui,
                    rect,
                    uv,
                    egui::Rect::from_min_max(rect.min, egui::pos2(x, rect.max.y)),
                );
                b.paint(
                    ui,
                    rect,
                    uv,
                    egui::Rect::from_min_max(egui::pos2(x, rect.min.y), rect.max),
                );
                ui.painter().line_segment(
                    [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                    (1., crate::theme::TEXT),
                );
                ui.painter().text(
                    rect.min + egui::vec2(8., 8.),
                    egui::Align2::LEFT_TOP,
                    "A",
                    crate::theme::semibold(ui, crate::theme::TITLE),
                    crate::theme::TEXT,
                );
                ui.painter().text(
                    rect.right_top() + egui::vec2(-8., 8.),
                    egui::Align2::RIGHT_TOP,
                    "B",
                    crate::theme::semibold(ui, crate::theme::TITLE),
                    crate::theme::TEXT,
                );
            } else {
                let draw_rect = if flat { c.map_canvas_rect(rect) } else { rect };
                a.paint(ui, draw_rect, uv, rect);
            }
        }
        c.inspectors.plane = None;
        if flat && !split {
            let map = c.map_canvas_rect(rect);
            if model && c.model_uv_visible() {
                c.paint_model_uv_wire(ui, map, rect);
            }
            c.viewport_gestures(ui, map);
            c.preview.navigation.moving = false;
        } else if split && !flat {
            let right = egui::Rect::from_min_size(
                rect.min + egui::vec2(available.x + crate::theme::SM, 0.),
                available,
            );
            let response = ui.interact(
                right,
                ui.scope_id().with("split-orbit"),
                egui::Sense::click_and_drag(),
            );
            let depth = self
                .shown
                .as_ref()
                .and_then(|(a, b)| b.as_ref().map_or_else(|| a.depth(), NativePreview::depth));
            if !c.canvas_eyedropper(&response, |pos| {
                self.surface_pick(right, pos, depth?.projection())
            }) {
                c.orbit_viewport(ui, &response, |uv| {
                    let depth = depth?;
                    Some(
                        self.depth_picker
                            .get_or_insert_with(|| DepthPicker::new(&state.device))
                            .sample(&state.device, &state.queue, depth, uv),
                    )
                });
            }
        } else if !split {
            // Brush, trim drops and guides on the Plane use the shown frame's
            // camera and rectangle.
            let plane = self
                .shown
                .as_ref()
                .and_then(|(a, _)| a.depth())
                .and_then(|depth| self.plane_view(rect, depth.projection()));
            c.inspectors.plane = plane;
            if plane.is_some() {
                c.trim_plane_guides(ui);
            }
            let color_pick = c.canvas_eyedropper(&response, |pos| {
                let (a, b) = self.shown.as_ref()?;
                let frame = if pos.x >= egui::lerp(rect.x_range(), self.view.split_fraction) {
                    b.as_ref().map_or_else(|| a.depth(), NativePreview::depth)
                } else {
                    a.depth()
                }?;
                self.surface_pick(rect, pos, frame.projection())
            });
            if !color_pick && model {
                let camera = self
                    .shown_projection
                    .filter(|(hash, _)| {
                        c.session()
                            .model_binding()
                            .is_some_and(|m| m.mesh.content_hash == *hash)
                    })
                    .map(|(_, camera)| camera)
                    .filter(|_| !c.model_preview_waits_for_bake());
                c.model_paint_gestures(ui, &response, camera);
            } else if !color_pick && plane.is_some() {
                c.plane_paint_gestures(ui, &response);
            }
            if !color_pick && c.session().history().active_stroke.is_none() {
                let depth = self.shown.as_ref().and_then(|(a, b)| {
                    let x = ui
                        .input(|i| i.pointer.interact_pos())
                        .map_or(rect.center().x, |pos| pos.x);
                    let use_b =
                        x >= egui::lerp(rect.x_range(), c.session().view_state().split_fraction);
                    if use_b && let Some(b) = b {
                        b.depth()
                    } else {
                        a.depth()
                    }
                });
                c.orbit_viewport(ui, &response, |uv| {
                    let depth = depth?;
                    Some(
                        self.depth_picker
                            .get_or_insert_with(|| DepthPicker::new(&state.device))
                            .sample(&state.device, &state.queue, depth, uv),
                    )
                });
            }
        }
        if self.depth_picker.is_some() {
            let _ = state.device.poll(wgpu::PollType::Poll);
        }
        let scale = if flat && !split {
            1.
        } else {
            c.library
                .settings
                .viewport
                .render_scale(c.preview.navigation.moving || c.preview.turntable)
        };
        self.extent = Extent {
            width: (extent.width as f32 * scale).round().max(1.) as u32,
            height: (extent.height as f32 * scale).round().max(1.) as u32,
        };
        if model {
            c.model_uv_inset(ui, allocated);
        }
        if matches!(
            c.workspace.mix.model.bake_status,
            Some(texelith_gpu::mesh_maps::ModelBakeStatus::Baking(_))
        ) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(35));
        } else if !c.model_preview_waits_for_bake() && self.needs_frame(c) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(1));
        }
    }
    fn surface_pick(
        &self,
        rect: egui::Rect,
        pos: egui::Pos2,
        camera: ProjectionCamera,
    ) -> Option<[f32; 2]> {
        // The renderer scales the Plane per axis (`ViewState::preview_scale`);
        // pick on the rectangle it drew.
        if let Some(plane) = self.plane_view(rect, camera) {
            return plane.hit(pos).map(|hit| hit.uv);
        }
        let screen = crate::inspectors::source_uv(rect, pos, 1)?;
        let uv = if matches!(self.view.mesh, PreviewMesh::Custom(_)) {
            mesh_maps::pick_surface_uv(self.custom.as_ref()?, camera, screen)?
        } else {
            mesh_maps::pick_surface_uv(&pbr::primitive(&self.view.mesh).ok()?, camera, screen)?
        };
        Some(texelith_gpu::compare::tile_uv(uv, self.view.tiles).0)
    }

    /// The Plane as the shown frame drew it, or `None` for other shapes.
    fn plane_view(&self, rect: egui::Rect, camera: ProjectionCamera) -> Option<plane::PlaneView> {
        let extent = self.shown_material_extent.unwrap_or(Extent::square(1));
        plane::PlaneView::new(&self.view, extent, rect, camera)
    }

    #[cfg(any(test, feature = "harness"))]
    pub fn take_ready(&mut self) -> Option<(CompletedPreview, Option<CompletedPreview>)> {
        self.ready.take()
    }
    #[cfg(any(test, feature = "harness"))]
    pub(crate) fn cached_materials(&self) -> impl Iterator<Item = &CompletedMaterial> {
        self.materials.iter().map(|(_, material)| material.as_ref())
    }
}

fn flat_mask_view(c: &Controls) -> bool {
    c.mask_view_active()
        && (c.blend_view.is_some()
            || !c.viewing_bound_model()
            || c.model_uv_visible()
            || c.mask_paint_target().is_none())
}

fn carries_geometry(map: MapKind) -> bool {
    map == MapKind::Mask || viewport_shared::MATERIAL_MAPS.contains(&map)
}

pub(super) fn inspect_map(c: &Controls) -> Option<MapKind> {
    c.preview.inspect_map.filter(|map| {
        c.session().view_state().mode == ViewMode::ThreeD
            && if *map == MapKind::Mask {
                c.mask_view.is_some() && c.blend_view.is_none() && !flat_mask_view(c)
            } else {
                c.session().snapshot().is_some_and(|s| {
                    s.graph
                        .material_outputs()
                        .is_some_and(|outputs| outputs.contains_key(map))
                })
            }
    })
}

fn requested_shadow_resolution(c: &Controls) -> pbr::ShadowResolution {
    c.library
        .settings
        .viewport
        .effective_shadow_resolution(c.preview.navigation.moving || c.preview.turntable)
}

fn requested_view(c: &Controls) -> ViewState {
    let mut view = c.session().view_state().clone();
    view.mesh = c.mix_preview_mesh().clone();
    let (s, t) = (-c.preview.environment_rotation.to_radians()).sin_cos();
    let [x, y, z] = view.light.direction;
    view.light.direction = [t * x + s * z, y, -s * x + t * z];
    if c.library.settings.viewport.moving_no_displacement
        && (c.preview.navigation.moving || c.preview.turntable)
    {
        view.displacement.enabled = false;
    }
    if c.model_preview_active()
        || !c.preview.compare_enabled
        || c.preview.split_view
        || c.mask_view_active()
    {
        view.capture_a = None;
        view.capture_b = None;
    }
    view.split_fraction = 0.5;
    view
}
