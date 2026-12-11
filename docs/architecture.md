# Architecture

| Crate | Owns | Workspace dependencies |
| --- | --- | --- |
| `texelith-core` | Authored documents, command and history contracts, validation, and evaluation graphs | None |
| `texelith-gpu` | wgpu graph evaluation, previews, mesh-map baking and export readback | Core |
| `texelith-io` | Image and mesh decoding, project persistence, and transactional export publication | Core |
| `texelith-ui-egui` | Desktop workspaces, input, application state and worker coordination | Core, GPU and I/O |

## Documents and workspaces

A `MaterialDocument` owns the base graph, the authored `LayerDoc` and an optional model binding. `LayerDoc` stores ordered layers and groups, placements, mask stacks and vector strokes. The model binding stores the linked mesh and its mesh-map recipe. Compilation turns the authored data into a validated evaluation graph. It filters projected strokes for the current mesh while retaining the original strokes in the document.

The desktop owns one `DocumentState` per workspace. Material has Generate, Tile and Paint panels. Mix has the layer stack, mask properties and the linked-model tools. They share the library, viewport, paint and export services. Each workspace retains its own session and view state when the other is active. Layer rows and layer properties read the authored document. The preview uses the graph to resolve evaluated outputs such as a layer's mask texture.

## Commands, history and workers

`command.rs` defines the stable request IDs, payloads and descriptors. `Session::dispatch` routes requests to the command groups under `texelith-core/src/session/`, then updates revisions and returns effects. Undo and redo replay `HistoryDiff` entries. A drag or stroke records one history entry when committed. Model binding, rebinding, removal and mesh-map recipe edits also replay through history.

The frontend executes asynchronous effects such as opening a project or decoding a linked image. The corresponding session completion validates the pending token and installs the result. Evaluation snapshots carry a graph generation, so GPU results and export captures can be tied to the input that produced them. Project files serialize the authored recipe, links and saved view. Exports evaluate the captured recipe and publish the resulting files through I/O.

`texelith-gpu/src/node_registry.rs` declares GPU nodes and connects their runtime modules and verification suites. See [ADR 0012](adr/0012-node-registry.md) for the registration contract.

## Verification and evidence

The UI crate's optional `harness` feature compiles smoke modes, screenshot scenarios, generated fixtures, and performance measurement. CI enables it for tests and Clippy. Standard release and package builds leave it off.

```powershell
cargo test --workspace --locked --features texelith-ui-egui/harness
cargo build --release --locked -p texelith-ui-egui --features harness
```

See the [CI guide](ci.md), [evidence capture guide](images/README.md), and [architecture decisions](adr/) for the associated checks and workflows.
