//! Layer document equivalence (F-3). Command scripts replayed against the
//! session must produce exactly the graphs, output cache keys, history shape,
//! selection and export bindings that the session produced before the layer
//! stack became an explicit document. The fixtures under `tests/fixtures/f3/`
//! were captured by these same scripts from the pre-document code (commit
//! 3ba9d26), including the schema-1 projects saved at the `Capture` steps.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use texelith_core::*;

const PORTS: [OutputPort; 10] = [
    OutputPort::Albedo,
    OutputPort::Roughness,
    OutputPort::Metallic,
    OutputPort::Height,
    OutputPort::Normal,
    OutputPort::Ao,
    OutputPort::Curvature,
    OutputPort::Edge,
    OutputPort::Cavity,
    OutputPort::Mask,
];

#[derive(Clone, Copy)]
enum Paint {
    Color,
    Height,
    Erase,
    Clone,
}

#[derive(Clone)]
enum Target {
    Layer(String),
    /// A material layer's private generator node, found through its channel edge.
    Private(String, OutputPort),
    Mask(String),
    /// The lowest-ID node of a kind, which is the base material's node.
    Base(fn(&MaterialNodeParams) -> bool),
}

#[derive(Clone)]
enum Step {
    AddPaint(String),
    AddDecal(String, u8),
    AddMaterial(String, u8),
    Paint(String, u64, Paint),
    MaskStroke(u64),
    Set(Target, ParameterId, ParameterValue),
    Gesture(Target, Vec<(ParameterId, ParameterValue)>),
    AddMask(String),
    RemoveMask(String),
    MaskSource(String, MaskSource),
    Move(String, usize),
    Remove(String),
    Select(Option<String>),
    ReplaceDecal(String, u8),
    ReplacePhoto(String, u8),
    Configure(bool, bool),
    SelectMap(MapKind),
    Export,
    Undo,
    Redo,
    Capture(&'static str),
}

#[path = "test_support/mod.rs"]
mod test_support;

fn photo(hash: u8, interpretation: InputInterpretation) -> SourceDescriptor {
    test_support::source(hash, 48, 32, interpretation)
}

fn layer_photo(hash: u8) -> SourceDescriptor {
    SourceDescriptor {
        extent: Extent::new(16 + u32::from(hash), 24).unwrap(),
        ..photo(hash, InputInterpretation::SrgbPhoto)
    }
}

fn keys(graph: &Graph) -> BTreeMap<MapKind, CacheKey> {
    let mut keys = BTreeMap::new();
    for node in graph.topological_material_nodes() {
        let inputs: Vec<_> = node
            .inputs
            .iter()
            .map(|e| keys[&(e.source.node, e.source.port.map_kind())])
            .collect();
        for port in PORTS.into_iter().filter(|p| node.has_output(*p)) {
            let extent = graph
                .material_output_extent(OutputRef {
                    node: node.id,
                    port,
                })
                .unwrap();
            let key = material_node_cache_key(
                node,
                port,
                &inputs,
                extent,
                extent,
                CacheRevisions::CURRENT,
            )
            .unwrap();
            keys.insert((node.id, port.map_kind()), key);
        }
    }
    graph
        .material_outputs()
        .unwrap()
        .iter()
        .map(|(map, r)| (*map, keys[&(r.node, *map)]))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(value: &impl serde::Serialize) -> String {
    hex(blake3::hash(&serde_json::to_vec(value).unwrap()).as_bytes())
}

struct Runner {
    session: Session,
    names: BTreeMap<String, NodeId>,
    token: u64,
    records: Vec<Value>,
    captures: BTreeMap<&'static str, Value>,
}

impl Runner {
    fn new(interpretation: InputInterpretation) -> Self {
        Self {
            session: Session::from_snapshot(EvaluationSnapshot {
                generation: 1,
                graph: demo_material_from_source(photo(1, interpretation)).unwrap(),
            }),
            names: BTreeMap::new(),
            token: 100,
            records: Vec::new(),
            captures: BTreeMap::new(),
        }
    }

    fn graph(&self) -> Graph {
        self.session.snapshot().unwrap().graph
    }

    fn id(&self, name: &str) -> NodeId {
        self.names[name]
    }

    fn resolve(&self, target: &Target) -> NodeId {
        let graph = self.graph();
        match target {
            Target::Layer(name) => self.id(name),
            Target::Private(name, port) => {
                graph
                    .material_node(self.id(name))
                    .unwrap()
                    .inputs
                    .iter()
                    .find(|e| e.port == InputPort::LayerChannel(*port))
                    .unwrap()
                    .source
                    .node
            }
            Target::Mask(name) => {
                graph
                    .material_node(self.id(name))
                    .unwrap()
                    .inputs
                    .iter()
                    .find(|e| e.port == InputPort::Mask)
                    .unwrap()
                    .source
                    .node
            }
            Target::Base(kind) => graph
                .material_nodes()
                .iter()
                .filter(|n| kind(&n.params))
                .map(|n| n.id)
                .min()
                .unwrap(),
        }
    }

    fn token(&mut self) -> ImportToken {
        self.token += 1;
        ImportToken(self.token)
    }

    fn dispatch(&mut self, request: CommandRequest) {
        self.session.dispatch(request).unwrap();
    }

    fn named_add(&mut self, name: &str) {
        let id = self.session.view_state().selected_layer.unwrap();
        self.names.insert(name.to_owned(), id);
    }

    fn stroke(&mut self, begin: CommandRequest, id: u64) {
        let stroke_id = StrokeId(id);
        self.dispatch(begin);
        self.dispatch(CommandRequest::AppendStroke {
            stroke_id,
            samples: vec![
                BrushSample {
                    uv: [0.4, 0.3],
                    pressure: 0.8,
                },
                BrushSample {
                    uv: [0.55, 0.35],
                    pressure: 1.0,
                },
            ],
        });
        self.dispatch(CommandRequest::CommitStroke { stroke_id });
    }

    fn run(&mut self, step: &Step) {
        let brush = Brush {
            radius: 0.1,
            hardness: 0.8,
            opacity: 1.0,
            mode: MaskMode::Replace,
            dynamics: Default::default(),
        };
        let sample = BrushSample {
            uv: [0.25, 0.25],
            pressure: 1.0,
        };
        match step {
            Step::AddPaint(name) => {
                self.dispatch(CommandRequest::AddPaintLayer {});
                self.named_add(name);
            }
            Step::AddDecal(name, hash) => {
                let token = self.token();
                self.dispatch(CommandRequest::AddDecalLayer {
                    token,
                    source: OpaqueLocator("decal.png".into()),
                });
                self.session
                    .complete_decal_import(token, layer_photo(*hash))
                    .unwrap();
                self.named_add(name);
            }
            Step::AddMaterial(name, hash) => {
                let token = self.token();
                self.dispatch(CommandRequest::AddMaterialLayer {
                    token,
                    source: OpaqueLocator("layer.png".into()),
                });
                self.session
                    .complete_layer_material_import(token, layer_photo(*hash))
                    .unwrap();
                self.named_add(name);
            }
            Step::ReplaceDecal(name, hash) => {
                let token = self.token();
                self.dispatch(CommandRequest::ReplaceDecalImage {
                    node: self.id(name),
                    token,
                    source: OpaqueLocator("decal.png".into()),
                });
                self.session
                    .complete_decal_import(token, layer_photo(*hash))
                    .unwrap();
            }
            Step::ReplacePhoto(name, hash) => {
                let token = self.token();
                self.dispatch(CommandRequest::ReplaceMaterialPhoto {
                    node: self.id(name),
                    token,
                    source: OpaqueLocator("layer.png".into()),
                });
                self.session
                    .complete_layer_material_import(token, layer_photo(*hash))
                    .unwrap();
            }
            Step::Paint(name, id, kind) => {
                let mut paint = PaintValues::default();
                let (mut erase, mut clone) = (false, None);
                match kind {
                    Paint::Color => {
                        paint.color = Some([0.8, 0.5, 0.2]);
                        paint.roughness = Some(0.3);
                    }
                    Paint::Height => paint.height = Some(0.7),
                    Paint::Erase => erase = true,
                    Paint::Clone => {
                        clone = Some(CloneSource {
                            offset: [-0.25, 0.125],
                            mode: CloneMode::Heal,
                        })
                    }
                }
                let begin = CommandRequest::BeginPaintStroke {
                    node: self.id(name),
                    stroke_id: StrokeId(*id),
                    brush,
                    paint,
                    erase,
                    clone,
                    sample,
                };
                self.stroke(begin, *id);
            }
            Step::MaskStroke(id) => {
                let node = self.resolve(&Target::Base(|p| {
                    matches!(p, MaterialNodeParams::PaintMask { .. })
                }));
                let begin = CommandRequest::BeginStroke {
                    node,
                    stroke_id: StrokeId(*id),
                    brush,
                    sample,
                };
                self.stroke(begin, *id);
            }
            Step::Set(target, parameter, value) => {
                let node = self.resolve(target);
                self.dispatch(CommandRequest::SetParameter {
                    address: ParameterAddress {
                        node,
                        parameter: *parameter,
                    },
                    value: value.clone(),
                    gesture: None,
                });
            }
            Step::Gesture(target, edits) => {
                let node = self.resolve(target);
                let gesture = GestureId(self.token);
                self.token += 1;
                self.dispatch(CommandRequest::BeginGesture {
                    gesture,
                    address: ParameterAddress {
                        node,
                        parameter: edits[0].0,
                    },
                });
                for (parameter, value) in edits {
                    self.dispatch(CommandRequest::SetParameter {
                        address: ParameterAddress {
                            node,
                            parameter: *parameter,
                        },
                        value: value.clone(),
                        gesture: Some(gesture),
                    });
                }
                self.dispatch(CommandRequest::CommitGesture { gesture });
            }
            Step::AddMask(name) => self.dispatch(CommandRequest::AddMask {
                node: self.id(name),
            }),
            Step::RemoveMask(name) => self.dispatch(CommandRequest::RemoveMask {
                node: self.id(name),
            }),
            Step::MaskSource(name, source) => self.dispatch(CommandRequest::SetMaskSource {
                node: self.id(name),
                source: *source,
            }),
            Step::Move(name, index) => self.dispatch(CommandRequest::MoveLayer {
                node: self.id(name),
                index: *index,
            }),
            Step::Remove(name) => self.dispatch(CommandRequest::RemoveLayer {
                node: self.id(name),
            }),
            Step::Select(name) => self.dispatch(CommandRequest::SelectLayer {
                node: name.as_ref().map(|n| self.id(n)),
            }),
            Step::Configure(seamless, painted_mask) => {
                self.dispatch(CommandRequest::ConfigureMaterial {
                    seamless: *seamless,
                    painted_mask: *painted_mask,
                })
            }
            Step::SelectMap(map) => self.dispatch(CommandRequest::SelectMap { map: *map }),
            Step::Export => {
                let settings = BuiltinExportPresets
                    .find("unreal-v1", 1)
                    .unwrap()
                    .bind(&self.graph(), &[])
                    .unwrap();
                self.dispatch(CommandRequest::SetExportSettings { settings });
            }
            Step::Undo => self.dispatch(CommandRequest::Undo),
            Step::Redo => self.dispatch(CommandRequest::Redo),
            Step::Capture(name) => {
                let project = self.project();
                self.captures.insert(name, project);
            }
        }
    }

    fn record(&self, label: String) -> Value {
        let graph = self.graph();
        let history = self.session.history();
        json!({
            "step": label,
            "graph": digest(&MaterialGraphDto::from(graph.clone())),
            "nodes": graph.material_nodes().len(),
            "keys": keys(&graph)
                .into_iter()
                .map(|(map, key)| (format!("{map:?}"), hex(&key.0)))
                .collect::<BTreeMap<_, _>>(),
            "stack": layer_stack(&graph).iter().map(|id| id.0).collect::<Vec<_>>(),
            "selected_layer": self.session.view_state().selected_layer.map(|id| id.0),
            "undo": history.undo_entries,
            "redo": history.redo_entries,
            "export": self.session.export_settings().map(digest),
        })
    }

    /// A schema-1 project of the current state, written as plain JSON so the
    /// fixture does not depend on later `ProjectFile` fields.
    fn project(&self) -> Value {
        let graph = self.graph();
        let mut assets: Vec<(Vec<u8>, InputInterpretation)> = Vec::new();
        for node in graph.material_nodes() {
            let source = match &node.params {
                MaterialNodeParams::LegacySource(s)
                | MaterialNodeParams::ColorSource(s)
                | MaterialNodeParams::HeightSource(s)
                | MaterialNodeParams::NormalSource { source: s, .. } => s,
                _ => continue,
            };
            let asset = (source.content_hash.to_vec(), source.interpretation);
            if !assets.contains(&asset) {
                assets.push(asset);
            }
        }
        let export = self.session.export_settings().cloned().unwrap_or_else(|| {
            ["unreal-v1", "gltf2-v1", "godot-v1", "blender-v1"]
                .into_iter()
                .find_map(|id| {
                    let preset = BuiltinExportPresets.find(id, 1).unwrap();
                    preset.bind(&graph, &[]).ok()
                })
                .unwrap_or_else(|| height_plan(&graph))
        });
        json!({
            "format": "texelith.project",
            "schema_version": 1,
            "graph": MaterialGraphDto::from(graph),
            "assets": assets.iter().enumerate().map(|(id, (hash, interpretation))| json!({
                "id": id + 1,
                "relative_path": format!("images/source-{}.png", id + 1),
                "decoded_hash": hash,
                "interpretation": interpretation,
            })).collect::<Vec<_>>(),
            "export": export,
            "view": SavedView::from(self.session.view_state().clone()),
        })
    }
}

/// Height-only stacks bind no engine preset; export the named height map.
fn height_plan(graph: &Graph) -> ExportPlan {
    let height = graph.material_outputs().unwrap()[&MapKind::Height];
    ExportPlan {
        source_extent: graph.material_output_extent(height).unwrap(),
        size: SizePolicy::Keep,
        padding: Boundary::Repeat,
        displacement: DisplacementSettings::default(),
        naming: "T_{name}_{map}".into(),
        profile: EngineProfile {
            id: "custom".into(),
            revision: 1,
            engine_safe_srgb: false,
            normal_convention: NormalConvention::OpenGl,
        },
        outputs: vec![ExportOutput {
            name: "height".into(),
            format: ExportFormat::Png16,
            channels: vec![ChannelSpec {
                source: ChannelSource::Map(height, Component::R),
                invert: false,
                transfer: Transfer::Linear,
            }],
            normal_has_negative_z: false,
            quantization: None,
            import_hints: None,
        }],
    }
}

fn s(name: &str) -> String {
    name.to_owned()
}

fn photo_script() -> Vec<Step> {
    use ParameterId as P;
    use ParameterValue as V;
    vec![
        Step::Export,
        Step::AddPaint(s("p1")),
        Step::Paint(s("p1"), 1, Paint::Color),
        Step::Paint(s("p1"), 2, Paint::Erase),
        Step::Paint(s("p1"), 3, Paint::Clone),
        Step::Set(Target::Layer(s("p1")), P::LayerOpacity, V::Float(0.5)),
        Step::Set(
            Target::Layer(s("p1")),
            P::LayerBlend,
            V::LayerBlend(LayerBlend::Multiply),
        ),
        Step::AddDecal(s("d1"), 2),
        Step::Set(Target::Layer(s("d1")), P::DecalCenterX, V::Float(0.3)),
        Step::Set(Target::Layer(s("d1")), P::DecalRotation, V::Float(7.0)),
        Step::Set(
            Target::Layer(s("d1")),
            P::DecalRoughnessEnabled,
            V::Bool(true),
        ),
        Step::Set(
            Target::Layer(s("d1")),
            P::DecalRoughnessValue,
            V::Float(0.4),
        ),
        Step::AddMask(s("d1")),
        Step::MaskSource(s("d1"), MaskSource::Edges),
        Step::Set(Target::Mask(s("d1")), P::MaskDetail, V::Float(0.6)),
        Step::MaskSource(s("d1"), MaskSource::AmbientOcclusion),
        Step::AddMaterial(s("m1"), 3),
        Step::AddMask(s("m1")),
        Step::Gesture(
            Target::Mask(s("m1")),
            vec![
                (P::MaskLow, V::Float(0.1)),
                (P::MaskHigh, V::Float(0.9)),
                (P::MaskLow, V::Float(0.15)),
            ],
        ),
        Step::Set(Target::Layer(s("m1")), P::HeightOffset, V::Float(0.2)),
        Step::Set(Target::Layer(s("m1")), P::HeightScale, V::Float(1.5)),
        Step::Set(
            Target::Private(s("m1"), OutputPort::Roughness),
            P::Base,
            V::Float(0.4),
        ),
        Step::Capture("photo-mixed"),
        Step::MaskSource(s("m1"), MaskSource::Height),
        Step::MaskSource(s("m1"), MaskSource::Noise),
        Step::Select(Some(s("p1"))),
        Step::AddMaterial(s("m2"), 4),
        Step::Move(s("m2"), 3),
        Step::Move(s("p1"), 2),
        Step::Configure(false, true),
        Step::Capture("photo-bypassed"),
        Step::ReplacePhoto(s("m1"), 5),
        Step::ReplaceDecal(s("d1"), 6),
        Step::Gesture(
            Target::Layer(s("m1")),
            vec![
                (P::HeightSoftness, V::Float(0.5)),
                (P::LayerOpacity, V::Float(0.75)),
                (P::CoverFromAbove, V::Bool(true)),
            ],
        ),
        Step::Set(
            Target::Base(|p| matches!(p, MaterialNodeParams::Roughness { .. })),
            P::Base,
            V::Float(0.55),
        ),
        Step::MaskStroke(9),
        Step::Remove(s("d1")),
        Step::Undo,
        Step::Redo,
        Step::Undo,
        Step::RemoveMask(s("m1")),
        Step::Undo,
        Step::Configure(true, false),
        Step::SelectMap(MapKind::Normal),
        Step::Select(None),
        Step::AddPaint(s("p2")),
        Step::Paint(s("p2"), 4, Paint::Color),
        Step::Undo,
        Step::Undo,
        Step::Undo,
        Step::Undo,
        Step::Undo,
        Step::Undo,
        Step::Redo,
        Step::Redo,
        Step::Redo,
        Step::Capture("photo-final"),
    ]
}

fn height_script() -> Vec<Step> {
    use ParameterId as P;
    use ParameterValue as V;
    vec![
        Step::AddPaint(s("p1")),
        Step::Paint(s("p1"), 1, Paint::Height),
        Step::AddMaterial(s("m1"), 2),
        Step::AddMask(s("m1")),
        Step::MaskSource(s("m1"), MaskSource::AmbientOcclusion),
        Step::Set(Target::Mask(s("m1")), P::MaskDetail, V::Float(0.9)),
        Step::AddDecal(s("d1"), 3),
        Step::Set(Target::Layer(s("d1")), P::DecalHeightEnabled, V::Bool(true)),
        Step::Configure(false, false),
        Step::Move(s("d1"), 0),
        Step::Capture("height"),
        Step::Configure(true, false),
        Step::Remove(s("p1")),
        Step::Undo,
    ]
}

fn normal_script() -> Vec<Step> {
    use ParameterId as P;
    use ParameterValue as V;
    vec![
        Step::AddMaterial(s("m1"), 2),
        Step::AddMask(s("m1")),
        Step::MaskSource(s("m1"), MaskSource::Edges),
        Step::AddPaint(s("p1")),
        Step::Paint(s("p1"), 1, Paint::Height),
        Step::Set(Target::Layer(s("m1")), P::HeightBlend, V::Bool(false)),
        Step::Capture("normal"),
        Step::Move(s("p1"), 0),
        Step::Undo,
        Step::Undo,
    ]
}

/// Many masked material layers: the stack F-2 hit the node limit with.
fn deep_script() -> Vec<Step> {
    let mut steps = Vec::new();
    for index in 0..20u8 {
        let name = format!("m{index}");
        steps.push(Step::AddMaterial(name.clone(), 2 + index % 4));
        steps.push(Step::AddMask(name.clone()));
        if index % 3 == 1 {
            steps.push(Step::MaskSource(name, MaskSource::AmbientOcclusion));
        }
    }
    steps.push(Step::Capture("deep"));
    steps
}

fn scripts() -> Vec<(&'static str, InputInterpretation, Vec<Step>)> {
    vec![
        ("photo", InputInterpretation::SrgbPhoto, photo_script()),
        ("height", InputInterpretation::LinearHeight, height_script()),
        ("normal", InputInterpretation::LinearNormal, normal_script()),
        ("deep", InputInterpretation::SrgbPhoto, deep_script()),
    ]
}

fn step_label(index: usize, step: &Step) -> String {
    let kind = match step {
        Step::AddPaint(_) => "add-paint",
        Step::AddDecal(..) => "add-decal",
        Step::AddMaterial(..) => "add-material",
        Step::Paint(..) => "paint",
        Step::MaskStroke(_) => "mask-stroke",
        Step::Set(..) => "set",
        Step::Gesture(..) => "gesture",
        Step::AddMask(_) => "add-mask",
        Step::RemoveMask(_) => "remove-mask",
        Step::MaskSource(..) => "mask-source",
        Step::Move(..) => "move",
        Step::Remove(_) => "remove",
        Step::Select(_) => "select",
        Step::ReplaceDecal(..) => "replace-decal",
        Step::ReplacePhoto(..) => "replace-photo",
        Step::Configure(..) => "configure",
        Step::SelectMap(_) => "select-map",
        Step::Export => "export",
        Step::Undo => "undo",
        Step::Redo => "redo",
        Step::Capture(_) => "capture",
    };
    format!("{index}:{kind}")
}

/// The session's document must be exactly what its graph decompiles to and
/// compile to exactly that graph.
fn assert_document_compiles(session: &Session) {
    let graph = MaterialGraphDto::from(session.snapshot().unwrap().graph);
    let document = session.layer_document().expect("material document");
    assert_eq!(document.compile().unwrap(), graph);
    let (base, layers) = decompile(&graph).unwrap();
    assert_eq!((&base, &layers), (&document.base, &document.layers));
}

fn replay(interpretation: InputInterpretation, steps: &[Step]) -> Runner {
    let mut runner = Runner::new(interpretation);
    let initial = runner.record(s("initial"));
    runner.records.push(initial);
    for (index, step) in steps.iter().enumerate() {
        runner.run(step);
        assert_document_compiles(&runner.session);
        let record = runner.record(step_label(index, step));
        runner.records.push(record);
    }
    runner
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/f3")
}

fn fixture(name: &str) -> Value {
    let text = std::fs::read_to_string(fixtures().join(name)).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn scripts_reproduce_the_graphs_keys_and_history_of_the_implicit_stack() {
    for (name, interpretation, steps) in scripts() {
        let runner = replay(interpretation, &steps);
        let expected = fixture(&format!("{name}.steps.json"));
        let expected = expected.as_array().unwrap();
        assert_eq!(runner.records.len(), expected.len(), "{name}");
        for (actual, expected) in runner.records.iter().zip(expected) {
            assert_eq!(actual, expected, "{name} {}", expected["step"]);
        }
        // Typed: an untyped JSON float can differ from its text in the last bit.
        for (capture, project) in &runner.captures {
            let mut expected: ProjectFile =
                serde_json::from_value(fixture(&format!("{capture}.v1.texelith.json"))).unwrap();
            // The replay creates a new document. Separate migration tests open the
            // original files and verify that their legacy view settings survive.
            expected.view.displacement = Displacement::for_new_document();
            expected.view.camera = Camera::for_preview(&expected.view.mesh);
            assert_eq!(
                serde_json::from_value::<ProjectFile>(project.clone()).unwrap(),
                expected,
                "{capture}"
            );
        }
    }
}

fn project_keys(project: &ValidatedProject) -> BTreeMap<MapKind, CacheKey> {
    keys(project.graph())
}

#[test]
fn f3_generated_v2_migrates_and_reopens_with_identical_keys() {
    let legacy = fixture("generated.v2.texelith.json");
    let opened = validate_project(serde_json::from_value(legacy).unwrap()).unwrap();
    let saved = serde_json::to_value(opened.document()).unwrap();
    assert!(saved["layers"]["layers"][0]["kind"]["Material"]["source"]["Generated"].is_object());
    let reopened = validate_project(serde_json::from_value(saved).unwrap()).unwrap();
    assert_eq!(opened.document(), reopened.document());
    assert_eq!(project_keys(&opened), project_keys(&reopened));
}

#[test]
fn schema_1_projects_migrate_open_evaluate_and_resave_identically() {
    for capture in [
        "photo-mixed",
        "photo-bypassed",
        "photo-final",
        "height",
        "normal",
        "deep",
    ] {
        let v1 = fixture(&format!("{capture}.v1.texelith.json"));
        let saved_graph: MaterialGraphDto = serde_json::from_value(v1["graph"].clone()).unwrap();
        let expected_keys = keys(&Graph::try_from(saved_graph.clone()).unwrap());
        let opened = validate_project(serde_json::from_value(v1.clone()).unwrap()).unwrap();
        // The compiled graph is the saved graph: same nodes, IDs, edges, keys.
        assert_eq!(MaterialGraphDto::from(opened.graph().clone()), saved_graph);
        assert_eq!(project_keys(&opened), expected_keys, "{capture}");
        let document = opened.document();
        assert_eq!(document.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(
            document.layers.ids(),
            layer_stack(opened.graph()),
            "{capture}"
        );
        assert!(
            document
                .graph
                .graph
                .iter()
                .all(|node| layer_stack(opened.graph()).iter().all(|id| *id != node.id))
        );
        assert_eq!(
            migrate_project(serde_json::from_value(v1.clone()).unwrap())
                .unwrap()
                .layers,
            document.layers
        );

        // Saving writes schema 2; reopening it is the same project.
        let v2 = serde_json::to_value(document).unwrap();
        assert_eq!(v2["schema_version"], 2);
        assert!(v2["layers"]["layers"].as_array().is_some());
        let reopened = validate_project(serde_json::from_value(v2.clone()).unwrap()).unwrap();
        assert_eq!(reopened.document(), document);
        assert_eq!(reopened.graph(), opened.graph());
        assert_eq!(project_keys(&reopened), expected_keys);
        assert_eq!(serde_json::to_value(reopened.document()).unwrap(), v2);

        // The session opens it onto the same document and keeps editing it.
        let mut session = Session::new();
        let token = ProjectOpenToken(7);
        session.begin_project_open(token).unwrap();
        session.complete_project_open(token, reopened).unwrap();
        assert_eq!(&session.snapshot().unwrap().graph, opened.graph());
        assert_document_compiles(&session);
        session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
        assert_document_compiles(&session);
        session.dispatch(CommandRequest::Undo).unwrap();
        assert_eq!(&session.snapshot().unwrap().graph, opened.graph());
    }
}

#[test]
fn moving_the_last_child_out_leaves_an_empty_passthrough_group() {
    let mut r = Runner::new(InputInterpretation::SrgbPhoto);
    r.dispatch(CommandRequest::AddPaintLayer {});
    let child = layer_stack(&r.graph())[0];
    r.dispatch(CommandRequest::GroupLayers { nodes: vec![child] });
    let group = layer_stack(&r.graph())[0];
    r.dispatch(CommandRequest::MoveLayerTo(LayerMoveTarget::Parent {
        node: child,
        index: 1,
        parent: None,
    }));
    let graph = r.graph();
    let empty = graph.material_node(group).unwrap();
    let inputs: Vec<_> = empty
        .inputs
        .iter()
        .map(|e| CacheKey([e.source.node.0 as u8; 32]))
        .collect();
    for (i, e) in empty
        .inputs
        .iter()
        .enumerate()
        .filter(|(_, e)| Some(e.port) == e.source.port.stack_input())
    {
        let extent = graph.material_output_extent(e.source).unwrap();
        assert_eq!(
            material_node_cache_key(
                empty,
                e.source.port,
                &inputs,
                extent,
                extent,
                CacheRevisions::CURRENT
            )
            .unwrap(),
            inputs[i]
        );
    }
    assert_document_compiles(&r.session);
}

#[test]
fn nested_groups_preserve_ids_and_validate_clipping_per_level() {
    let mut runner = Runner::new(InputInterpretation::SrgbPhoto);
    let base_nodes = runner.graph().material_nodes().len();
    for _ in 0..10 {
        runner.dispatch(CommandRequest::AddPaintLayer {});
    }
    let leaves = layer_stack(&runner.graph());
    let group = |runner: &mut Runner, nodes: Vec<NodeId>| {
        runner.dispatch(CommandRequest::GroupLayers { nodes });
        layer_stack(&runner.graph())[0]
    };
    assert!(
        runner
            .session
            .dispatch(CommandRequest::SetClip {
                node: leaves[0],
                clip: true
            })
            .is_err()
    );
    for &node in &leaves[1..3] {
        runner.dispatch(CommandRequest::SetClip { node, clip: true });
    }
    assert!(
        runner
            .session
            .dispatch(CommandRequest::GroupLayers {
                nodes: vec![leaves[0], leaves[3]]
            })
            .is_err()
    );
    let inner = group(&mut runner, leaves[..3].to_vec());
    let middle = group(&mut runner, vec![inner, leaves[3]]);
    let outer = group(&mut runner, vec![middle, leaves[4]]);
    assert_eq!(base_nodes, 10);
    assert_eq!(runner.graph().material_nodes().len(), base_nodes + 13);
    assert!(
        runner
            .session
            .dispatch(CommandRequest::GroupLayers { nodes: vec![outer] })
            .is_err()
    );
    assert!(
        runner
            .session
            .dispatch(CommandRequest::SetClip {
                node: inner,
                clip: true
            })
            .is_err()
    );
    assert_document_compiles(&runner.session);
    for &node in &leaves[1..3] {
        let graph = runner.graph();
        let clip = graph
            .material_node(node)
            .unwrap()
            .inputs
            .iter()
            .find(|e| e.port == InputPort::Clip)
            .unwrap();
        assert_eq!(
            clip.source,
            OutputRef {
                node: leaves[0],
                port: OutputPort::BlendMask
            }
        );
    }

    let before = runner.session.layer_document().unwrap().clone();
    let move_to = |parent| {
        serde_json::from_value::<CommandRequest>(json!({
            "id": "layer.move", "payload": {"node": leaves[9], "index": 1, "parent": parent}
        }))
        .unwrap()
    };
    runner.dispatch(move_to(Some(outer)));
    let moved = runner.session.layer_document().unwrap().clone();
    assert_ne!(before, moved);
    assert_document_compiles(&runner.session);
    runner.dispatch(CommandRequest::Undo);
    assert_eq!(runner.session.layer_document().unwrap(), &before);
    runner.dispatch(CommandRequest::Redo);
    assert_eq!(runner.session.layer_document().unwrap(), &moved);
    runner.dispatch(move_to(None));
    assert_eq!(layer_stack(&runner.graph())[1], leaves[9]);
    let grouped = runner.session.layer_document().unwrap().clone();
    runner.dispatch(CommandRequest::UngroupLayer { node: middle });
    let ungrouped = runner.session.layer_document().unwrap().clone();
    runner.dispatch(CommandRequest::Undo);
    assert_eq!(runner.session.layer_document().unwrap(), &grouped);
    runner.dispatch(CommandRequest::Redo);
    assert_eq!(runner.session.layer_document().unwrap(), &ungrouped);
    assert_document_compiles(&runner.session);
    let opened = validate_project(serde_json::from_value(runner.project()).unwrap()).unwrap();
    let wire = serde_json::to_vec(opened.document()).unwrap();
    let reopened = validate_project(serde_json::from_slice(&wire).unwrap()).unwrap();
    assert_eq!(reopened.graph(), &runner.graph());
    let snapshot = runner.session.snapshot().unwrap();
    ExportCapture::new(
        &snapshot,
        runner.session.document_revision(),
        &reopened.document().export,
    )
    .unwrap();
}

#[test]
fn schema_2_rejects_documents_that_are_not_canonical() {
    let v1 = fixture("photo-mixed.v1.texelith.json");
    let document = validate_project(serde_json::from_value(v1).unwrap())
        .unwrap()
        .into_document();
    let reject = |edit: &dyn Fn(&mut ProjectFile)| {
        let mut file = document.clone();
        edit(&mut file);
        assert!(validate_project(file).is_err());
    };
    // A layer node ID that collides with a base node.
    reject(&|file| file.layers.layers[0].id = LayerId(file.graph.graph[0].id.0));
    // A layer document over a full (schema-1 style) graph.
    reject(&|file| {
        file.graph = MaterialGraphDto::from(validate_project(file.clone()).unwrap().graph().clone())
    });
    // A mask on a paint layer.
    reject(&|file| {
        let mask = file
            .layers
            .layers
            .iter()
            .find_map(|layer| layer.mask.clone())
            .unwrap();
        let paint = file
            .layers
            .layers
            .iter_mut()
            .find(|layer| matches!(layer.kind, LayerKind::Paint { .. }))
            .unwrap();
        paint.mask = Some(mask);
    });
    // A schema-1 project cannot carry a document.
    reject(&|file| file.schema_version = 1);
    // Unknown schemas stay unsupported.
    reject(&|file| file.schema_version = 3);
}

#[test]
fn undo_and_redo_of_every_layer_command_restore_identical_documents_and_graphs() {
    use ParameterId as P;
    use ParameterValue as V;
    let mut runner = Runner::new(InputInterpretation::SrgbPhoto);
    let steps = [
        Step::AddPaint(s("p1")),
        Step::Paint(s("p1"), 1, Paint::Color),
        Step::AddDecal(s("d1"), 2),
        Step::AddMaterial(s("m1"), 3),
        Step::AddMask(s("m1")),
        Step::MaskSource(s("m1"), MaskSource::Edges),
        Step::AddMask(s("d1")),
        Step::Set(Target::Mask(s("m1")), P::MaskDetail, V::Float(0.7)),
        Step::Gesture(
            Target::Mask(s("d1")),
            vec![(P::MaskLow, V::Float(0.5)), (P::MaskHigh, V::Float(0.55))],
        ),
        Step::Set(
            Target::Private(s("m1"), OutputPort::Metallic),
            P::Threshold,
            V::Float(0.25),
        ),
        Step::ReplacePhoto(s("m1"), 4),
        Step::ReplaceDecal(s("d1"), 5),
        Step::Move(s("p1"), 2),
        Step::Configure(false, false),
        Step::RemoveMask(s("d1")),
        Step::Remove(s("m1")),
        Step::Remove(s("p1")),
    ];
    for step in &steps {
        let before = (
            runner.graph(),
            runner.session.layer_document().unwrap().clone(),
        );
        let undo_before = runner.session.history().undo_entries;
        runner.run(step);
        let after = (
            runner.graph(),
            runner.session.layer_document().unwrap().clone(),
        );
        // Each command, including a grouped gesture, is one history step.
        assert_eq!(runner.session.history().undo_entries, undo_before + 1);
        runner.dispatch(CommandRequest::Undo);
        assert_document_compiles(&runner.session);
        assert_eq!(
            (
                runner.graph(),
                runner.session.layer_document().unwrap().clone()
            ),
            before
        );
        runner.dispatch(CommandRequest::Redo);
        assert_document_compiles(&runner.session);
        assert_eq!(
            (
                runner.graph(),
                runner.session.layer_document().unwrap().clone()
            ),
            after
        );
    }
}

#[test]
fn forty_masked_material_layers_compile_and_validate() {
    let mut runner = Runner::new(InputInterpretation::SrgbPhoto);
    for index in 0..40u8 {
        let name = format!("m{index}");
        runner.run(&Step::AddMaterial(name.clone(), 2 + index % 4));
        runner.run(&Step::AddMask(name.clone()));
        if index % 2 == 0 {
            runner.run(&Step::MaskSource(name, MaskSource::Edges));
        }
    }
    let graph = runner.graph();
    assert!(graph.material_nodes().len() > 256);
    assert!(graph.material_nodes().len() <= MAX_MATERIAL_NODES);
    assert_eq!(layer_stack(&graph).len(), 40);
    assert_document_compiles(&runner.session);
    let dto = MaterialGraphDto::from(graph.clone());
    dto.validate().unwrap();
    assert_eq!(Graph::try_from(dto).unwrap(), graph);
    assert_eq!(keys(&graph).len(), graph.material_outputs().unwrap().len());
}

#[test]
fn the_node_limit_counts_compiled_nodes() {
    let mut runner = Runner::new(InputInterpretation::SrgbPhoto);
    let mut added = 0u8;
    let error = loop {
        let token = runner.token();
        runner.dispatch(CommandRequest::AddMaterialLayer {
            token,
            source: OpaqueLocator("layer.png".into()),
        });
        match runner
            .session
            .complete_layer_material_import(token, layer_photo(2 + added % 4))
        {
            Ok(_) => added += 1,
            Err(error) => break error,
        }
    };
    assert_eq!(
        error,
        CommandError::Core(CoreError::InvalidMaterial(
            "material graph requires 1..=1024 nodes"
        ))
    );
    let graph = runner.graph();
    assert!(graph.material_nodes().len() + 7 > MAX_MATERIAL_NODES);
    let document = runner.session.layer_document().unwrap();
    assert_eq!(document.layers.layers.len(), usize::from(added));
    assert_document_compiles(&runner.session);
}
