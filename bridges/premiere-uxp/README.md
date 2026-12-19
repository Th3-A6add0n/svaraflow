# SvaraFlow Premiere Pro UXP companion

UXP plugin `com.svaraflow.bridge.uxp`: connects to the same per-user app bridge
file (`app.svaraflow.desktop/bridge.json`) and local WebSocket server as the CEP
extension (`../premiere-cep/`). It serves `restore.batch` (clone items back with
fresh handles per batch), `markers.apply`, bin move and `clips.read`.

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
