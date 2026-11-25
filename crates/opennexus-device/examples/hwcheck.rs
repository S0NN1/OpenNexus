//! Needs a real Nexus; check the test card on the strip by eye.
//!
//! cargo run -p opennexus-device --example hwcheck --release [-- --touch SECONDS]

use std::time::{Duration, Instant};

use opennexus_device::{Display, HEIGHT, HidNexus, WIDTH};

fn test_card() -> Vec<u8> {
    // Expect six bars on the slot grid (x = 108*slot), white gaps, and a grey ramp along the bottom.
    let bars: [[u8; 3]; 6] = [
        [229, 57, 53],
        [251, 140, 0],
        [253, 216, 53],
        [67, 160, 71],
        [30, 136, 229],
        [142, 36, 170],
    ];
    let mut rgb = vec![0u8; WIDTH * HEIGHT * 3];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let px = if y >= HEIGHT - 8 {
                let v = (x * 255 / (WIDTH - 1)) as u8;
                [v, v, v]
            } else {
                let slot = (x / 108).min(5);
                if x - slot * 108 >= 100 {
                    [255, 255, 255]
                } else {
                    bars[slot]
                }
            };
            rgb[(y * WIDTH + x) * 3..][..3].copy_from_slice(&px);
        }
    }
    rgb
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let touch_secs: u64 = std::env::args()
        .skip_while(|a| a != "--touch")
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let mut nx = HidNexus::open(Duration::from_secs(5))?;
    println!("{:#?}", nx.info()?);
    nx.set_brightness(100)?;

    let card = test_card();
    let mut times = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        nx.push_frame(&card)?;
        times.push(t.elapsed());
    }
    times.sort();
    println!(
        "frame upload: min {:.1} ms, median {:.1} ms, max {:.1} ms  (~{:.1} fps max)",
        times[0].as_secs_f64() * 1e3,
        times[2].as_secs_f64() * 1e3,
        times[4].as_secs_f64() * 1e3,
        1.0 / times[2].as_secs_f64()
    );

    if touch_secs > 0 {
        println!("logging touches for {touch_secs}s ...");
        let end = Instant::now() + Duration::from_secs(touch_secs);
        while Instant::now() < end {
            if let Some(ev) = nx.poll_event(Duration::from_millis(100))? {
                println!("{ev:?} zone={}", ev.zone());
            }
        }
    }
    Ok(())
}
