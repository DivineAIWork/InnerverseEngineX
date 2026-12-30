//! How many scenes are drawn at the same time, and with what. A scene gets in when the processor, the memory and the
//! graphics card have room for it at that moment, whichever video it belongs to. When drawing fails on one graphics card,
//! the next try uses the other one, and then the processor alone, which every computer has.

use crate::load::{Load, Meter};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use uuid::Uuid;

/// What draws the pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    StrongCard,
    OtherCard,
    Processor,
}

impl With {
    pub const ALL: [With; 3] = [With::StrongCard, With::OtherCard, With::Processor];

    /// The word for the drawing part, and what the browser is told.
    pub fn word(self) -> &'static str {
        ["strong", "other", "processor"][self as usize]
    }

    pub fn of(word: &str) -> With {
        Self::ALL.into_iter().find(|w| w.word() == word).unwrap_or(With::StrongCard)
    }

    pub fn flags(self) -> &'static [&'static str] {
        match self {
            // A laptop with two graphics cards gives a browser the weak one, to save power.
            With::StrongCard => &["--force_high_performance_gpu", "--ignore-gpu-blocklist"],
            With::OtherCard => &["--force_low_power_gpu", "--ignore-gpu-blocklist"],
            // Without the second word 3D scenes would still go to a graphics card.
            With::Processor => &["--disable-gpu", "--use-angle=swiftshader"],
        }
    }

    pub fn told(self) -> &'static str {
        ["the graphics card", "the other graphics card", "the processor"][self as usize]
    }
}

/// What one scene of 1920 x 1080 takes: its encoder, and each browser that draws a part of it.
const ENCODER_MB: u64 = 450;
const BROWSER_MB: u64 = 500;
const BROWSER_THREADS: f64 = 3.0;
const BROWSER_GRAPHICS_MB: u64 = 200;
/// A graphics card needs this much for the screen and the programs of the person.
const GRAPHICS_KEPT_MB: u64 = 300;
/// Until then a new scene is not yet seen in what the computer says about itself.
const YOUNG: Duration = Duration::from_secs(8);
/// The same for a scene that ended.
const GOING: Duration = Duration::from_secs(3);
/// How long a graphics card that failed is only used when nothing else works.
const REST: Duration = Duration::from_secs(10 * 60);

/// The part of the decision that does not change while EngineX is open.
#[derive(Clone, Copy)]
struct Computer {
    threads: usize,
    memory_mb: u64,
    most: usize,
}

impl Computer {
    fn browsers(&self) -> u32 {
        if self.threads >= 8 { 3 } else { 2 }
    }

    /// The memory that stays free for the person's own programs.
    fn kept_mb(&self) -> u64 {
        (self.memory_mb / 12).clamp(500, 3000)
    }

    /// Browsers for one more scene, or none when it has to wait. `young`: the browsers of scenes that have just begun.
    fn fits(&self, load: &Load, running: usize, young: &[u32]) -> Option<u32> {
        let soon: u64 = young.iter().map(|b| ENCODER_MB + u64::from(*b) * BROWSER_MB).sum();
        let free = load.memory_mb.map_or(u64::MAX, |m| m.saturating_sub(self.kept_mb() + soon));
        let by_memory = (1..=self.browsers()).rev().find(|b| ENCODER_MB + u64::from(*b) * BROWSER_MB <= free);
        // One scene is always drawn, also on a computer that is busy or small.
        if running == 0 {
            return Some(by_memory.unwrap_or(1));
        }
        let begun: u32 = young.iter().sum();
        let busy = load.busy + f64::from(begun) * BROWSER_THREADS / self.threads as f64;
        let graphics = load.graphics.is_none_or(|g| g.busy < 0.9);
        by_memory.filter(|_| running < self.most && busy < 0.85 && graphics)
    }
}

#[derive(Default)]
struct State {
    load: Load,
    inside: Vec<(Uuid, u32, Instant)>,
    /// Browsers of scenes that ended a moment ago. The computer still counts them as busy.
    left: Vec<(u32, Instant)>,
    failed: [Option<Instant>; 3],
}

#[derive(Clone)]
pub struct Room {
    computer: Computer,
    state: Arc<Mutex<State>>,
    changed: Arc<Notify>,
}

/// A scene's place. Dropping it lets the next one in.
pub struct Place {
    room: Room,
    id: Uuid,
    pub browsers: u32,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut s = self.room.state.lock().unwrap();
        s.inside.retain(|x| x.0 != self.id);
        s.left.retain(|x| x.1.elapsed() < GOING);
        s.left.push((self.browsers, Instant::now()));
        drop(s);
        self.room.changed.notify_one();
    }
}

impl Room {
    /// `most`: never more scenes than this, when the person said so.
    pub fn open(most: Option<usize>) -> Room {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        let memory_mb = crate::machine::memory_mb().unwrap_or(4000);
        let room = Room { computer: Computer { threads, memory_mb, most: most.unwrap_or_else(|| most_of(threads, memory_mb)) }, state: Arc::default(), changed: Arc::default() };
        let (state, changed) = (Arc::downgrade(&room.state), Arc::downgrade(&room.changed));
        std::thread::spawn(move || {
            let mut meter = Meter::default();
            loop {
                let load = meter.look();
                let (Some(s), Some(c)) = (state.upgrade(), changed.upgrade()) else { return };
                s.lock().unwrap().load = load;
                c.notify_one();
                drop((s, c));
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
        room
    }

    pub fn most(&self) -> usize {
        self.computer.most
    }

    fn fits(&self, s: &State) -> Option<u32> {
        let young: Vec<u32> = s.inside.iter().filter(|x| x.2.elapsed() < YOUNG).map(|x| x.1).collect();
        let gone: u32 = s.left.iter().filter(|x| x.1.elapsed() < GOING).map(|x| x.0).sum();
        let busy = (s.load.busy - f64::from(gone) * BROWSER_THREADS / self.computer.threads as f64).max(0.0);
        self.computer.fits(&Load { busy, ..s.load }, s.inside.len(), &young)
    }

    /// Would one more scene be drawn at once? `given`: the work that is here already, of which some may still wait.
    pub fn free(&self, given: usize) -> bool {
        let s = self.state.lock().unwrap();
        given <= s.inside.len() && self.fits(&s).is_some()
    }

    /// Waits until this scene has room.
    pub async fn enter(&self, id: Uuid) -> Place {
        loop {
            {
                let mut s = self.state.lock().unwrap();
                if let Some(browsers) = self.fits(&s) {
                    s.inside.push((id, browsers, Instant::now()));
                    return Place { room: self.clone(), id, browsers };
                }
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), self.changed.notified()).await;
        }
    }

    /// What to draw with, in this order: a card that failed a short time ago or is full comes later.
    pub fn ways(&self) -> Vec<With> {
        let s = self.state.lock().unwrap();
        let full = s.load.graphics.is_some_and(|g| g.free_mb < GRAPHICS_KEPT_MB + BROWSER_GRAPHICS_MB * u64::from(self.computer.browsers()));
        let mut ways = With::ALL.to_vec();
        ways.sort_by_key(|w| (s.failed[*w as usize].is_some_and(|t| t.elapsed() < REST), full && *w == With::StrongCard));
        ways
    }

    /// The scene could be drawn with another way, so this one has a problem of its own.
    pub fn failed(&self, way: With) {
        self.state.lock().unwrap().failed[way as usize] = Some(Instant::now());
    }
}

fn most_of(threads: usize, memory_mb: u64) -> usize {
    (threads / 2).min((memory_mb / (ENCODER_MB + BROWSER_MB)) as usize).clamp(1, 12)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::Graphics;

    fn load(busy: f64, memory: u64) -> Load {
        Load { busy, memory_mb: Some(memory), graphics: None }
    }

    #[test]
    fn scenes_get_in_while_there_is_room() {
        let c = Computer { threads: 16, memory_mb: 16_000, most: 8 };
        assert_eq!(c.fits(&load(0.1, 9000), 0, &[]), Some(3));
        // The first scene has not shown yet what it takes, and it is counted already.
        assert_eq!(c.fits(&load(0.1, 9000), 1, &[3]), Some(3));
        assert_eq!(c.fits(&load(0.1, 9000), 2, &[3, 3]), None, "the processor is taken");
        assert_eq!(c.fits(&load(0.5, 9000), 3, &[]), Some(3));
        assert_eq!(c.fits(&load(0.9, 9000), 1, &[]), None);
        assert_eq!(c.fits(&load(0.2, 9000), 8, &[]), None, "no more than the most");
        // Little memory: fewer browsers, and then nobody else gets in.
        assert_eq!(c.fits(&load(0.2, 2400), 1, &[]), Some(1));
        assert_eq!(c.fits(&load(0.2, 1500), 1, &[]), None);
        assert_eq!(c.fits(&load(1.0, 100), 0, &[]), Some(1), "one scene is always drawn");
        let game = Load { graphics: Some(Graphics { free_mb: 4000, busy: 0.97 }), ..load(0.3, 9000) };
        assert_eq!(c.fits(&game, 1, &[]), None, "somebody else uses the graphics card");
        // A large computer draws many at once, and a small one draws one after the other.
        let large = Computer { threads: 64, memory_mb: 128_000, most: most_of(64, 128_000) };
        assert_eq!(large.fits(&load(0.1, 100_000), 5, &[3, 3, 3, 3, 3]), Some(3));
        assert_eq!((most_of(64, 128_000), most_of(4, 8000), most_of(2, 2000)), (12, 2, 1));
    }

    #[tokio::test]
    async fn a_place_is_given_to_the_next_scene() {
        let room = Room::open(Some(1));
        let first = room.enter(Uuid::new_v4()).await;
        assert!(!room.free(1));
        let r2 = room.clone();
        let next = tokio::spawn(async move { r2.enter(Uuid::new_v4()).await.browsers });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!next.is_finished());
        drop(first);
        assert!(next.await.unwrap() >= 1);
        assert!(room.free(0) && !room.free(1), "work that is still waiting is counted");
    }

    #[test]
    fn a_card_with_a_problem_comes_last() {
        let room = Room { computer: Computer { threads: 8, memory_mb: 8000, most: 2 }, state: Arc::default(), changed: Arc::default() };
        assert_eq!(room.ways(), With::ALL);
        room.failed(With::StrongCard);
        assert_eq!(room.ways(), [With::OtherCard, With::Processor, With::StrongCard]);
        *room.state.lock().unwrap() = State { load: Load { graphics: Some(Graphics { free_mb: 500, busy: 0.0 }), ..load(0.1, 8000) }, ..State::default() };
        assert_eq!(room.ways(), [With::OtherCard, With::Processor, With::StrongCard], "a full card");
        assert_eq!(With::of(With::Processor.word()), With::Processor);
    }
}
