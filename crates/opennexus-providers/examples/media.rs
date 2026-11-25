//! Usage: cargo run -p opennexus-providers --example media [playpause|next]
fn main() {
    let m = opennexus_providers::media::Media::new();
    m.now("");
    std::thread::sleep(std::time::Duration::from_millis(2500));
    for f in ["", "spotify"] {
        match m.now(f) {
            Some(i) => println!(
                "[{f:>7}] {} - {} ({}) from {} playing={} {}/{} s art={:?}",
                i.artist,
                i.title,
                i.album,
                i.source,
                i.playing,
                i.position_ms / 1000,
                i.duration_ms / 1000,
                m.art(f).map(|a| (a.width, a.height))
            ),
            None => println!("[{f:>7}] no session"),
        }
    }
    let cmd = match std::env::args().nth(1).as_deref() {
        Some("playpause") => opennexus_providers::media::MediaCommand::PlayPause,
        Some("next") => opennexus_providers::media::MediaCommand::Next,
        _ => return,
    };
    m.control(cmd, "");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    println!("after {cmd:?}: {:?}", m.now("").map(|i| (i.title, i.playing)));
}
