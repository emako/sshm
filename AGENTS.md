# AGENTS.md

## Build & run after changes

After **every** code change that affects the app:

1. Build the **debug** binary:
   ```bash
   cargo build
   ```
2. If the binary is locked / in use (Windows: “Access is denied”, “being used by another process”), **kill** the running process first, then rebuild:
   ```powershell
   # Windows
   Get-Process sshm -ErrorAction SilentlyContinue | Stop-Process -Force
   # or
   taskkill /F /IM sshm.exe
   ```
   ```bash
   # Unix
   pkill -f 'target/debug/sshm' || true
   ```
3. Run the debug build so the change can be verified in the TUI/CLI:
   ```bash
   cargo run
   # or
   ./target/debug/sshm      # Unix
   .\target\debug\sshm.exe  # Windows
   ```

Do not skip this loop after UI, CLI, or config-related edits. Prefer debug over release for iteration.

## Git commits

- Commit message / commit info must **not** end with a period (`.`)
