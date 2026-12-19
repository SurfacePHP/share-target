Linux and Windows: configure the file manager action to launch the packaged application with `--surface-share` followed by 1–8 absolute file paths. Call peek on launch. Requires confirmation (Zenity or Windows PowerShell). Private copies are limited to 32 MiB per import. This is a file action, not a system-wide share sheet. No text import on these targets.

Build with `cargo build --release --manifest-path native/windows/Cargo.toml`. Install the library in the SDK plugin cache for this target.
