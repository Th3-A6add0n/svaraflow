# Premiere Pro bridge (CEP)

CEP 12 extension `com.svaraflow.bridge`: invisible, starts with Premiere Pro,
reads `{port, token}` from the per-user app bridge file and keeps a WebSocket
connection with reconnect. It runs the ExtendScript executor for `sequence.get`
(with `Track.isLocked`), `scope.get`, `audio.map`, host-render WAV,
`backup.create` (sequence clone into `SvaraFlow/Backups`), `cut.batch` (the
sequence-razor fallback used only when the UXP companion is not connected; it
temporarily locks non-target tracks and restores every lock state), working-track
clear, `transitions.apply` (QE, matching non-empty QE items) and `restore.prepare`.

The app shell installs this folder per user through `core-host`'s
`SystemInstaller` (copy the extension, set `PlayerDebugMode=1` for the CSXS
version of each installed Premiere release) and removes only this extension
folder (registry flags stay unchanged). Development host runs load the same
extension from the per-user CEP extensions folder.

The companion UXP plugin (`../premiere-uxp/`) serves markers and read-back on a
second WebSocket connection with the same token. Both components are product
code: no probe project names, no reference-product material and no third-party
code.
