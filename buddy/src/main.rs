#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod devices;
mod games;
mod platform;
mod raven;
mod shortcuts;
mod widgets;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "--rw-record" | "bridge" | "overlay" | "play"))
    {
        ravenswatch_buddy::plugin::install_sink(raven::paint);
        return ravenswatch_buddy::standalone();
    }
    if args.iter().any(|s| {
        matches!(
            s.as_str(),
            "--daemon" | "--status" | "--shutdown" | "--install-gsi"
        )
    }) {
        dk2b::standalone();
        return Ok(());
    }

    let mut registry = platform::Registry::default();
    registry.register(games::dota());
    registry.register(games::ravenswatch());
    let game = args
        .windows(2)
        .find(|a| a[0] == "--game")
        .map(|a| a[1].as_str());
    registry.run(game)
}
