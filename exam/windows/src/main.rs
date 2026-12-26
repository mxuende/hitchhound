//! The contest between LagCam and its rivals on a real Windows computer. See docs/CONTEST.md.

mod json;
mod plan;
mod rng;
#[cfg(windows)]
mod win;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    if args.is_empty() { eprintln!("{}", win::cast::run()); std::process::exit(1) }
}
