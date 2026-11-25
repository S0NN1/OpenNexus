//! Release builds on Windows have no console (GUI subsystem), so the log always goes to a file as well.

use std::fs::File;
use std::io::Write;
use std::sync::Mutex;

struct Tee(Option<Mutex<File>>);

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(f) = &self.0
            && let Ok(mut f) = f.lock()
        {
            let _ = f.write_all(buf);
        }
        let _ = std::io::stderr().write_all(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = &self.0
            && let Ok(mut f) = f.lock()
        {
            let _ = f.flush();
        }
        Ok(())
    }
}

pub fn init() {
    #[cfg(all(windows, not(debug_assertions)))]
    opennexus_platform::attach_parent_console();
    let tee = Tee(opennexus_core::paths::open_log("opennexusd").map(Mutex::new));
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .target(env_logger::Target::Pipe(Box::new(tee)))
        .init();
}
