//! Usage: cargo run -p opennexus-providers --example dump [-- PREFIX]
fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let mut s = opennexus_providers::Sensors::new();
    s.read(&filter);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    for r in s.read(&filter) {
        println!("{:<28} {:<22} {:>8.1} {}", r.id, r.label, r.value, r.unit);
    }
}
