# SvaraFlow Premiere Pro UXP companion

UXP plugin `com.svaraflow.bridge.uxp`: connects to the same per-user app bridge
file (`app.svaraflow.desktop/bridge.json`) and local WebSocket server as the CEP
extension (`../premiere-cep/`). It serves `uxp.cut.batch` (clone extra kept
pieces, trim originals/clones and move them in separate bounded transactions of
at most 100 actions, fresh project/sequence/editor/track/item handles and a
target sequence addressed by id), `restore.batch` (clone items back with fresh
handles per batch), `markers.apply` and `clips.read`.

The UXP cut is the primary Premiere cut. All host times cross the bridge as
decimal tick strings and become `TickTime` values through `createWithTicks`;
the plugin never computes float seconds. Every request error is caught and
answered with a stable error code. Each batch constructs and adds actions one
at a time inside its transaction and throws if a constructor fails so Premiere
does not commit a partial edit; the host can retry that batch safely. Holding a
whole batch of native action objects before adding them triggered crashes on
26.5.2. Track items are matched and used from the single fetch in that batch;
a second refetch by index could select a different item after asynchronous
reads and reject a valid trim. When this companion is not connected the app
falls back to the CEP sequence-razor cut and shows a slower-path notice.

It is loaded in development through the Adobe UXP Developer Tool; UPIA `.ccx`
packaging is T7. Both components are product code: no probe project names, no
reference-product material and no third-party code.

## UXP network permission (security note)

The development manifest uses `requiredPermissions.network.domains: "all"` on
manifestVersion 5. That is development-only and must never ship: the release
gate in `tools/release_tree.py` refuses a tree whose UXP manifests contain
that value. The supported restricted manifest mechanism (or the recorded host
constraint) and UPIA installation are T7 release/security work.

The product bridge never ships probe project guards or probe project names; it
acts on the sequence the user selected and the app passed in.
