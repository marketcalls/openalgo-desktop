//! `openalgo-server`: OpenAlgo with no window, for a server or any computer
//! that opens it in a browser (docs/server-build.md, W2). Built with
//! `--no-default-features --features server`; the commands live in the
//! library (`openalgo_desktop_lib::headless`).

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    openalgo_desktop_lib::headless::main(&args)
}
