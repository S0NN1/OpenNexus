use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use log::{debug, info, warn};
use opennexus_device::{Display, ProblemKind};
use opennexus_ipc::DeviceProblem;

use crate::{DevCmd, Event};

/// Bounds command latency and idle wakeups (~50/s) while connected.
const POLL: Duration = Duration::from_millis(20);
pub const RETRY: Duration = Duration::from_secs(2);

/// Called on the device thread for every (re)connect. The string describes the display.
pub type Opener = Box<dyn FnMut() -> opennexus_device::Result<(Box<dyn Display>, String)> + Send>;

fn wire(kind: ProblemKind) -> DeviceProblem {
    match kind {
        ProblemKind::InUse => DeviceProblem::InUse,
        ProblemKind::NotFound => DeviceProblem::NotFound,
        ProblemKind::CantOpen => DeviceProblem::CantOpen,
        ProblemKind::Other => DeviceProblem::Other,
    }
}

#[derive(Default)]
struct Latest {
    frame: Option<Arc<Vec<u8>>>,
    brightness: Option<u8>,
}

impl Latest {
    /// False means shut down.
    fn keep(&mut self, cmd: DevCmd) -> bool {
        match cmd {
            DevCmd::Frame(f) => self.frame = Some(f),
            DevCmd::Brightness(b) => self.brightness = Some(b),
            DevCmd::Shutdown => return false,
        }
        true
    }
}

pub fn spawn(
    mut open: Opener,
    retry: Duration,
    cmds: Receiver<DevCmd>,
    events: Sender<Event>,
) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name("device".into())
        .spawn(move || {
            let mut latest = Latest::default();
            let mut reported_down = false;
            // So a different error (found but not openable, handshake...) is logged too.
            let mut last_err = String::new();
            loop {
                let (mut dev, info) = match open() {
                    Ok(d) => d,
                    Err(e) => {
                        let problem = wire(e.kind());
                        let e = e.to_string();
                        if !reported_down {
                            last_err.clone_from(&e);
                            let _ = events.send(Event::DeviceDown(problem, e));
                            reported_down = true;
                        } else if e != last_err {
                            info!("still no device: {e}");
                            last_err = e;
                        }
                        // Any command ends the wait early, so the studio's "Check again" (a redraw)
                        // retries at once.
                        match cmds.recv_timeout(retry).map(|cmd| latest.keep(cmd)) {
                            Ok(true) | Err(RecvTimeoutError::Timeout) => {}
                            Ok(false) | Err(RecvTimeoutError::Disconnected) => return,
                        }
                        continue;
                    }
                };
                reported_down = false;
                let _ = events.send(Event::DeviceUp(info));
                if let Some(b) = latest.brightness {
                    let _ = dev.set_brightness(b);
                }
                if let Some(f) = &latest.frame {
                    let _ = dev.push_frame(f);
                }

                if let Err(e) = serve(dev.as_mut(), &cmds, &events, &mut latest) {
                    match e {
                        Stop::Shutdown => {
                            // Like the stock software's power-off: black, backlight off.
                            let _ = dev.fill([0, 0, 0]);
                            let _ = dev.set_brightness(0);
                            return;
                        }
                        Stop::Lost(e) => {
                            let _ = events.send(Event::DeviceDown(wire(e.kind()), e.to_string()));
                            reported_down = true;
                            if !sit_out(retry, &cmds, &mut latest) {
                                return;
                            }
                        }
                    }
                }
            }
        })
        .expect("spawn device thread")
}

/// The display needs the whole delay to come back. Commands are taken in meanwhile, so a shutdown
/// isn't held up; false means shut down.
fn sit_out(delay: Duration, cmds: &Receiver<DevCmd>, latest: &mut Latest) -> bool {
    let until = Instant::now() + delay;
    loop {
        match cmds.recv_deadline(until).map(|cmd| latest.keep(cmd)) {
            Ok(true) => {}
            Err(RecvTimeoutError::Timeout) => return true,
            Ok(false) | Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

enum Stop {
    Shutdown,
    Lost(opennexus_device::DeviceError),
}

fn serve(
    dev: &mut dyn Display,
    cmds: &Receiver<DevCmd>,
    events: &Sender<Event>,
    latest: &mut Latest,
) -> Result<(), Stop> {
    loop {
        let mut frame = None;
        loop {
            match cmds.try_recv() {
                Ok(DevCmd::Frame(f)) => frame = Some(f),
                Ok(DevCmd::Brightness(b)) => {
                    latest.brightness = Some(b);
                    dev.set_brightness(b).map_err(Stop::Lost)?;
                }
                Ok(DevCmd::Shutdown) | Err(TryRecvError::Disconnected) => return Err(Stop::Shutdown),
                Err(TryRecvError::Empty) => break,
            }
        }
        if let Some(f) = frame {
            dev.push_frame(&f).map_err(Stop::Lost)?;
            debug!("frame pushed");
            latest.frame = Some(f);
        }
        match dev.poll_event(POLL) {
            Ok(Some(ev)) => {
                if events
                    .send(Event::Touch {
                        pressed: ev.pressed,
                        x: u32::from(ev.x),
                    })
                    .is_err()
                {
                    return Err(Stop::Shutdown);
                }
            }
            Ok(None) => {}
            Err(e) => {
                warn!("read failed: {e}");
                return Err(Stop::Lost(e));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::{RecvTimeoutError, unbounded};
    use opennexus_device::{DeviceError, TouchEvent};

    const WAIT: Duration = Duration::from_secs(5);
    const TINY: Duration = Duration::from_millis(1);
    /// A retry delay no test can sit out, so finishing proves the wait was cut short.
    const NEVER: Duration = Duration::from_secs(600);

    struct Fake {
        ops: Sender<String>,
        unplug: Receiver<()>,
    }

    impl Display for Fake {
        fn push_frame(&mut self, rgb: &[u8]) -> opennexus_device::Result<()> {
            let _ = self.ops.send(format!("frame {}", rgb[0]));
            Ok(())
        }
        fn set_brightness(&mut self, percent: u8) -> opennexus_device::Result<()> {
            let _ = self.ops.send(format!("brightness {percent}"));
            Ok(())
        }
        fn fill(&mut self, rgb: [u8; 3]) -> opennexus_device::Result<()> {
            let _ = self.ops.send(format!("fill {rgb:?}"));
            Ok(())
        }
        fn poll_event(&mut self, timeout: Duration) -> opennexus_device::Result<Option<TouchEvent>> {
            match self.unplug.recv_timeout(timeout) {
                Ok(()) => Err(DeviceError::ShortWrite {
                    written: 0,
                    expected: 1,
                }),
                Err(_) => Ok(None),
            }
        }
    }

    struct Plugged {
        ops: Receiver<String>,
        unplug: Sender<()>,
    }

    impl Plugged {
        fn next_ops(&self, n: usize) -> Vec<String> {
            (0..n).map(|_| self.ops.recv_timeout(WAIT).unwrap()).collect()
        }
    }

    type Script = Sender<opennexus_device::Result<Fake>>;

    fn fake() -> (Fake, Plugged) {
        let (ops_tx, ops) = unbounded();
        let (unplug, unplug_rx) = unbounded();
        (
            Fake {
                ops: ops_tx,
                unplug: unplug_rx,
            },
            Plugged { ops, unplug },
        )
    }

    /// With nothing scripted, the strip is absent.
    fn start(retry: Duration) -> (Script, Sender<DevCmd>, Receiver<Event>, JoinHandle<()>) {
        let (script, next) = unbounded::<opennexus_device::Result<Fake>>();
        let open: Opener = Box::new(move || match next.try_recv() {
            Ok(Ok(dev)) => Ok((Box::new(dev) as Box<dyn Display>, "Fake Nexus".into())),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(DeviceError::NotFound { hint: "Absent." }),
        });
        let (cmds, cmd_rx) = unbounded();
        let (ev_tx, events) = unbounded();
        let thread = spawn(open, retry, cmd_rx, ev_tx);
        (script, cmds, events, thread)
    }

    fn state(events: &Receiver<Event>) -> String {
        match events.recv_timeout(WAIT).unwrap() {
            Event::DeviceUp(info) => format!("up: {info}"),
            Event::DeviceDown(problem, why) => format!("down {problem:?}: {why}"),
            other => panic!("{other:?}"),
        }
    }

    fn frame(n: u8) -> DevCmd {
        DevCmd::Frame(Arc::new(vec![n]))
    }

    fn stop(cmds: &Sender<DevCmd>, thread: JoinHandle<()>) {
        cmds.send(DevCmd::Shutdown).unwrap();
        let (done_tx, done) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || done_tx.send(thread.join().is_ok()));
        assert_eq!(done.recv_timeout(WAIT), Ok(true), "shutdown was not prompt");
    }

    #[test]
    fn reconnects_and_restores_the_latest_frame_and_brightness() {
        let (first, strip) = fake();
        let (script, cmds, events, thread) = start(TINY);
        assert_eq!(state(&events), "down NotFound: iCUE Nexus not found. Absent.");
        // A different failure while already down is logged, not reported again.
        script
            .send(Err(DeviceError::ShortWrite {
                written: 1,
                expected: 2,
            }))
            .unwrap();
        script.send(Ok(first)).unwrap();
        assert_eq!(state(&events), "up: Fake Nexus");

        cmds.send(DevCmd::Brightness(40)).unwrap();
        cmds.send(frame(1)).unwrap();
        assert_eq!(strip.next_ops(2), ["brightness 40", "frame 1"]);
        cmds.send(frame(2)).unwrap();
        assert_eq!(strip.next_ops(1), ["frame 2"]);

        strip.unplug.send(()).unwrap();
        assert_eq!(state(&events), "down Other: short write: 0 of 1 bytes");
        let (second, strip) = fake();
        script.send(Ok(second)).unwrap();
        assert_eq!(state(&events), "up: Fake Nexus");
        assert_eq!(strip.next_ops(2), ["brightness 40", "frame 2"]);

        stop(&cmds, thread);
        assert_eq!(strip.next_ops(2), ["fill [0, 0, 0]", "brightness 0"]);
        assert_eq!(
            events.recv_timeout(TINY).err(),
            Some(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn keeps_what_arrived_while_the_strip_was_away() {
        let (script, cmds, events, thread) = start(TINY);
        assert_eq!(state(&events), "down NotFound: iCUE Nexus not found. Absent.");
        cmds.send(DevCmd::Brightness(70)).unwrap();
        cmds.send(frame(3)).unwrap();
        cmds.send(frame(4)).unwrap();
        while !cmds.is_empty() {
            std::thread::yield_now();
        }
        let (dev, strip) = fake();
        script.send(Ok(dev)).unwrap();
        assert_eq!(state(&events), "up: Fake Nexus");
        assert_eq!(strip.next_ops(2), ["brightness 70", "frame 4"]);
        stop(&cmds, thread);
    }

    #[test]
    fn every_kind_of_error_has_its_wire_name() {
        assert_eq!(wire(ProblemKind::InUse), DeviceProblem::InUse);
        assert_eq!(wire(ProblemKind::NotFound), DeviceProblem::NotFound);
        assert_eq!(wire(ProblemKind::CantOpen), DeviceProblem::CantOpen);
        assert_eq!(wire(ProblemKind::Other), DeviceProblem::Other);
    }

    #[test]
    fn shutdown_is_prompt_while_the_strip_is_absent() {
        let (_script, cmds, events, thread) = start(NEVER);
        assert_eq!(state(&events), "down NotFound: iCUE Nexus not found. Absent.");
        stop(&cmds, thread);
    }

    #[test]
    fn shutdown_is_prompt_just_after_the_strip_is_lost() {
        let (script, cmds, events, thread) = start(NEVER);
        let (dev, strip) = fake();
        // The first attempt may run before this arrives; a command cuts the wait short.
        script.send(Ok(dev)).unwrap();
        cmds.send(frame(1)).unwrap();
        while !matches!(events.recv_timeout(WAIT).unwrap(), Event::DeviceUp(_)) {}
        strip.unplug.send(()).unwrap();
        assert_eq!(state(&events), "down Other: short write: 0 of 1 bytes");
        stop(&cmds, thread);
    }
}
