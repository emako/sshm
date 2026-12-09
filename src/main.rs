use std::process::ExitCode;

fn main() -> ExitCode {
    // Velopack startup hooks must run first so install/update/uninstall events are handled.
    sshm::version::init_velopack();

    let code = sshm::cli::run();
    ExitCode::from((code & 0xff) as u8)
}
