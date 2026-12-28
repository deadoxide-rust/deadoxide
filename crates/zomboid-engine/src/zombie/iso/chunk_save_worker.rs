//! zombie.iso.ChunkSaveWorker, the writing half of HotsaveAncilliarySystems: the original runs a hot save on the World
//! Streamer's thread, the game's thread goes on. Here the state is taken on the window's thread, which owns it, and
//! the files are read and written by this thread, one after the other in the order asked.
//!
//! Whoever reads or writes a file of the save elsewhere calls `finish` first.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::thread::ThreadId;

type Job = Box<dyn FnOnce() -> Result<(), String> + Send>;

enum Order {
    /// `first`: the player of a hot save
    Write {
        first: bool,
        job: Job,
        _queued: Queued,
    },
    Reached(Sender<()>),
}

/// Counted in `QUEUED` until the job is done, or lost with its thread.
struct Queued;

impl Queued {
    fn new() -> Self {
        QUEUED.fetch_add(1, Ordering::AcqRel);
        Queued
    }
}

impl Drop for Queued {
    fn drop(&mut self) {
        QUEUED.fetch_sub(1, Ordering::AcqRel);
    }
}

static QUEUED: AtomicUsize = AtomicUsize::new(0);
/// The player of this hot save was not written: the rest would be of a later time than the player, and is left out.
static NO_PLAYER: AtomicBool = AtomicBool::new(false);
static WORKER: OnceLock<Option<(Sender<Order>, ThreadId)>> = OnceLock::new();

fn run(first: bool, job: Job) {
    if first {
        NO_PLAYER.store(false, Ordering::Release);
    } else if NO_PLAYER.load(Ordering::Acquire) {
        return;
    }
    let _t = crate::perf::span("hot save to disk");
    if let Err(e) = job() {
        eprintln!("ingame: hot save: {e}");
        NO_PLAYER.fetch_or(first, Ordering::AcqRel);
    }
}

fn order(first: bool, job: Job) {
    let worker = WORKER.get_or_init(|| {
        let (orders, taken) = channel::<Order>();
        let thread = std::thread::Builder::new()
            .name("Hot Save".into())
            // reserved, not used: as the window's thread, where this ran (`zomboid-client/build.rs`)
            .stack_size(64 << 20)
            .spawn(move || {
                for order in taken {
                    match order {
                        Order::Write { first, job, .. } => run(first, job),
                        Order::Reached(reply) => drop(reply.send(())),
                    }
                }
            });
        thread.ok().map(|t| (orders, t.thread().id()))
    });
    let order = Order::Write {
        first,
        job,
        _queued: Queued::new(),
    };
    // no thread to be had (a browser, or one that panicked): written here
    let left = match worker {
        Some((orders, _)) => orders.send(order).err().map(|e| e.0),
        None => Some(order),
    };
    if let Some(Order::Write { first, job, .. }) = left {
        run(first, job);
    }
}

/// PlayerDB.savePlayers of a hot save. When it fails, what `write` is given until the next hot save is left out.
pub fn write_player(job: impl FnOnce() -> Result<(), String> + Send + 'static) {
    order(true, Box::new(job));
}

/// One more file of the hot save, after the ones asked before.
pub fn write(job: impl FnOnce() -> Result<(), String> + Send + 'static) {
    order(false, Box::new(job));
}

/// A hot save is still being written.
pub fn busy() -> bool {
    QUEUED.load(Ordering::Acquire) != 0
}

/// Waits until every file asked so far is written.
pub fn finish() {
    let Some(Some((orders, thread))) = WORKER.get() else {
        return;
    };
    // a job reads the save through the same functions as everyone
    if !busy() || *thread == std::thread::current().id() {
        return;
    }
    let (reply, reached) = channel();
    if orders.send(Order::Reached(reply)).is_ok() {
        // an error: the thread ended, with nothing left to wait for
        let _ = reached.recv();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn files_keep_their_order_and_follow_only_a_written_player() {
        let done = Arc::new(Mutex::new(Vec::new()));
        let job = |name: &'static str, result: Result<(), String>| {
            let done = Arc::clone(&done);
            move || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                // a job may read the save
                finish();
                done.lock().unwrap().push(name);
                result
            }
        };
        write_player(job("player", Ok(())));
        write(job("map_meta", Err("a full disk".into())));
        write(job("map_t", Ok(())));
        write_player(job("no player", Err("a locked database".into())));
        write(job("left out", Ok(())));
        assert!(busy());
        finish();
        assert!(!busy());
        assert_eq!(
            *done.lock().unwrap(),
            ["player", "map_meta", "map_t", "no player"]
        );
    }
}
