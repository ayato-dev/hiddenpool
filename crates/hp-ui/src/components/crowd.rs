//! What the beasts of the pool are doing. Each keeps the moment it woke up or fell asleep, and
//! how it looks follows from that and from the time alone; [`super::pool`] draws it.

use std::sync::LazyLock;
use std::time::Duration;

use crate::Picture;
use crate::motion::{CALM, SLOW, hop, way};

pub(crate) const COLUMNS: u8 = 11;
pub(crate) const ROWS: u8 = 5;
/// The mark takes the places of so many beasts each way.
pub(crate) const MARK: u8 = 3;
/// Its place, by the column and the row it begins in.
pub(crate) const MARK_AT: (u8, u8) = ((COLUMNS - MARK) / 2, (ROWS - MARK) / 2);

/// Between the mark and the farthest beast, when a wave goes through the pool.
const SPREAD: Duration = Duration::from_millis(420);
/// Between beasts that wake up at one stroke.
const NEXT: Duration = Duration::from_millis(18);
const WAKING_HOP: Duration = Duration::from_millis(320);
/// The hops of joy: how long each lasts and how high it goes.
const JOY: [(Duration, f32); 2] = [
    (Duration::from_millis(380), 0.27),
    (Duration::from_millis(240), 0.09),
];

/// Heights are parts of the side of a beast.
const WAKING_HEIGHT: f32 = 0.16;
/// How far below its place a beast appears.
const DEPTH: f32 = 0.45;
/// How much of a sleeping beast is seen.
const PALE: f32 = 0.38;

/// The beasts are drawn from this word. With it no two neighbours have the same colour.
const WORD: &str = "pool-10360";

/// A beast and its place.
pub(crate) struct Member {
    pub(crate) column: u8,
    pub(crate) row: u8,
    pub(crate) picture: Picture,
    /// The way to it from the mark, from 0 to 1.
    remoteness: f32,
    /// It is awake as soon as this share of the beasts is.
    share: f32,
}

/// In the order they wake up in: from the mark outwards, though never one neighbour after
/// another.
pub(crate) static MEMBERS: LazyLock<Vec<Member>> = LazyLock::new(|| {
    let from_middle = |at: u8, count: u8| f32::from(at.abs_diff(count / 2));
    let mut members: Vec<Member> = (0..ROWS)
        .flat_map(|row| (0..COLUMNS).map(move |column| (column, row)))
        .filter_map(|(column, row)| {
            let (x, y) = (from_middle(column, COLUMNS), from_middle(row, ROWS));
            let is_mark = x.max(y) <= f32::from(MARK / 2);
            // A crowd has no corners.
            let is_corner = column % (COLUMNS - 1) == 0 && row % (ROWS - 1) == 0;
            (!is_mark && !is_corner).then(|| Member {
                column,
                row,
                picture: Picture::from_id(&format!("{WORD}-{column}-{row}")),
                remoteness: x.hypot(y) / f32::from(COLUMNS / 2).hypot(1.),
                share: 1.,
            })
        })
        .collect();
    let turn = |member: &Member| {
        let scatter = f32::from((member.column * 7 + member.row * 5) % 11);
        member.remoteness + scatter / 40.
    };
    members.sort_by(|a, b| turn(a).total_cmp(&turn(b)));
    #[allow(clippy::cast_precision_loss, reason = "there are a few dozen of them")]
    let count = members.len() as f32;
    let mut awake = 0.;
    for member in &mut members {
        awake += 1.;
        member.share = awake / count;
    }
    members
});

/// How many are awake when `share` of them are.
pub(crate) fn awake_of(share: f32) -> usize {
    MEMBERS.partition_point(|member| member.share <= share)
}

/// Since when a beast has been awake or asleep.
#[derive(Debug, Clone, Copy)]
struct Spell {
    is_awake: bool,
    /// `None`: from the very beginning.
    since: Option<Duration>,
    /// How much of it was seen then.
    seen: f32,
}

impl Spell {
    fn has_begun(&self, now: Duration) -> bool {
        self.since.is_none_or(|since| since <= now)
    }

    fn opacity(&self, now: Duration) -> f32 {
        let target = if self.is_awake { 1. } else { PALE };
        self.since.map_or(target, |since| {
            let passed = way(now.saturating_sub(since), CALM);
            self.seen + (target - self.seen) * passed
        })
    }

    fn height(&self, now: Duration) -> f32 {
        let woke = self.since.filter(|_| self.is_awake);
        woke.map_or(0., |since| {
            hop(now.saturating_sub(since), WAKING_HOP) * WAKING_HEIGHT
        })
    }
}

/// How a beast looks at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub(crate) is_awake: bool,
    pub(crate) opacity: f32,
    /// Above its place, as a part of its side.
    pub(crate) height: f32,
}

impl Look {
    /// For whoever wants no movement.
    pub(crate) fn still(is_awake: bool) -> Self {
        Self {
            is_awake,
            opacity: if is_awake { 1. } else { PALE },
            height: 0.,
        }
    }
}

/// All moments are counted from the first time the pool is drawn.
#[derive(Debug)]
pub(crate) struct Crowd {
    spells: Vec<Spell>,
    awake: usize,
    /// The one under the pointer is awake as well.
    pointed: Option<usize>,
    cheered: Option<Duration>,
    /// Everything has come to rest by then.
    rests_from: Duration,
}

impl Crowd {
    pub(crate) fn new(awake: usize) -> Self {
        let spell = |place| Spell {
            is_awake: place < awake,
            since: None,
            seen: 1.,
        };
        Self {
            spells: (0..MEMBERS.len()).map(spell).collect(),
            awake,
            pointed: None,
            cheered: None,
            rests_from: SPREAD + SLOW,
        }
    }

    /// From `now` on the first `awake` are awake. Several at one stroke go one after another.
    pub(crate) fn wake(&mut self, awake: usize, now: Duration) {
        let before = std::mem::replace(&mut self.awake, awake);
        for (nth, place) in (0..).zip(before..awake) {
            self.turn(place, true, now + NEXT * nth, now);
        }
        for (nth, place) in (0..).zip((awake..before).rev()) {
            if self.pointed != Some(place) {
                self.turn(place, false, now + NEXT * nth, now);
            }
        }
    }

    /// The pointer lies on the beast `at`.
    pub(crate) fn point(&mut self, at: Option<usize>, now: Duration) {
        if let Some(left) = std::mem::replace(&mut self.pointed, at) {
            self.turn(left, left < self.awake, now, now);
        }
        if let Some(place) = at {
            self.turn(place, true, now, now);
        }
    }

    pub(crate) fn is_pointed(&self, place: usize) -> bool {
        self.pointed == Some(place)
    }

    fn turn(&mut self, place: usize, is_awake: bool, since: Duration, now: Duration) {
        let Some(spell) = self.spells.get_mut(place) else {
            return;
        };
        if spell.is_awake != is_awake {
            *spell = Spell {
                is_awake,
                since: Some(since),
                seen: spell.opacity(now),
            };
            self.rests_from = self.rests_from.max(since + WAKING_HOP.max(CALM));
        }
    }

    /// Everybody jumps for joy, those next to the mark first.
    pub(crate) fn cheer(&mut self, now: Duration) {
        self.cheered = Some(now);
        let hops: Duration = JOY.iter().map(|(length, _)| *length).sum();
        self.rests_from = self.rests_from.max(now + SPREAD + hops);
    }

    pub(crate) fn moves(&self, now: Duration) -> bool {
        now < self.rests_from
    }

    pub(crate) fn look(&self, place: usize, now: Duration) -> Look {
        let (spell, remoteness) = (self.spells[place], MEMBERS[place].remoteness);
        let come = self.come(remoteness, now);
        Look {
            is_awake: spell.is_awake == spell.has_begun(now),
            opacity: come.opacity * spell.opacity(now),
            height: come.height + spell.height(now),
        }
    }

    /// The mark comes first and never sleeps with the others.
    pub(crate) fn mark(&self, now: Duration) -> Look {
        self.come(0., now)
    }

    /// What everybody does: comes up from below at the beginning, and jumps for joy.
    fn come(&self, remoteness: f32, now: Duration) -> Look {
        let delay = SPREAD.mul_f32(remoteness);
        let come = way(now.saturating_sub(delay), SLOW);
        let joy = self.cheered.map_or(0., |cheered| {
            let mut from = cheered + delay;
            JOY.iter().fold(0., |height, &(length, high)| {
                let elapsed = now.saturating_sub(from);
                from += length;
                height + hop(elapsed, length) * high
            })
        });
        Look {
            is_awake: true,
            opacity: come,
            height: joy - (1. - come) * DEPTH,
        }
    }
}

/// How the mark feels about what is going on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Calm,
    /// It looks around for somebody.
    Waits,
    /// Something has just gone well.
    Glad,
    Asleep,
}

/// What goes on by itself, while nothing happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Idle {
    pub(crate) mark_is_awake: bool,
    pub(crate) mark_looks_right: bool,
    /// Opens its eyes for a while if it sleeps.
    pub(crate) peeks: Option<usize>,
    /// Closes its eyes for a moment if it is awake.
    pub(crate) blinks: Option<usize>,
}

/// How long a closed eye stays closed; nothing by itself is quicker.
pub(crate) const BEAT: Duration = Duration::from_millis(150);

impl Idle {
    /// The mark blinks three times in this many beats, twice in a row at the end.
    pub(crate) const ROUND: usize = 44;

    /// What it looks like without movement.
    pub(crate) fn still(mood: Mood) -> Self {
        Self {
            mark_is_awake: mood != Mood::Asleep,
            mark_looks_right: false,
            peeks: None,
            blinks: None,
        }
    }

    /// `beat`: how many beats have passed since the pool came.
    pub(crate) fn at(beat: usize, mood: Mood) -> Self {
        /// One beast after another does something; the stride makes them strangers.
        const TURN: usize = 8;
        const STRIDE: usize = 19;
        const PEEK: usize = 6;

        if mood == Mood::Asleep {
            return Self::still(mood);
        }
        let in_round = beat % Self::ROUND;
        let has_just_come = beat < 4;
        let somebody = (beat >= TURN).then(|| beat / TURN * STRIDE % MEMBERS.len());
        Self {
            mark_is_awake: !has_just_come && !matches!(in_round, 20 | 40 | 42),
            mark_looks_right: match mood {
                Mood::Waits => beat / 6 % 2 == 1,
                _ => (26..36).contains(&in_round),
            },
            peeks: somebody.filter(|_| beat % TURN < PEEK),
            blinks: somebody.filter(|_| beat.is_multiple_of(TURN)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    const LONG: Duration = Duration::from_secs(9);

    fn awake(crowd: &Crowd, now: Duration) -> Vec<bool> {
        (0..MEMBERS.len())
            .map(|place| crowd.look(place, now).is_awake)
            .collect()
    }

    #[test]
    fn every_beast_has_a_place_of_its_own_beside_the_mark() {
        let places: HashSet<_> = MEMBERS.iter().map(|m| (m.column, m.row)).collect();
        assert_eq!(places.len(), MEMBERS.len());
        let around = usize::from(COLUMNS * ROWS - MARK * MARK) - 4;
        assert_eq!(MEMBERS.len(), around, "everywhere but in the corners");
        assert!(!places.contains(&(COLUMNS / 2, ROWS / 2)));
    }

    #[test]
    fn neighbours_differ_in_colour() {
        let colors: HashMap<_, _> = MEMBERS
            .iter()
            .map(|member| ((member.column, member.row), member.picture.color()))
            .collect();
        for (&(column, row), color) in &colors {
            for neighbour in [(column + 1, row), (column, row + 1)] {
                assert_ne!(colors.get(&neighbour), Some(color), "{column}, {row}");
            }
        }
    }

    #[test]
    fn as_many_wake_up_as_the_share_says() {
        let count = MEMBERS.len();
        assert_eq!([0., 0.5, 1.].map(awake_of), [0, count / 2, count]);
        assert_eq!(awake_of(0.999), count - 1, "the last one waits for the end");
    }

    #[test]
    fn the_wave_goes_outwards_but_not_from_one_neighbour_to_the_next() {
        let far = |members: &[Member]| -> f32 { members.iter().map(|m| m.remoteness).sum() };
        let (first, last) = MEMBERS.split_at(MEMBERS.len() / 2);
        assert!(far(first) < far(last));
        let neighbours = MEMBERS
            .windows(2)
            .filter(|two| {
                two[0].column.abs_diff(two[1].column) + two[0].row.abs_diff(two[1].row) == 1
            })
            .count();
        assert!(neighbours < MEMBERS.len() / 8, "{neighbours} of them");
    }

    #[test]
    fn at_one_stroke_they_still_wake_up_one_after_another() {
        let mut crowd = Crowd::new(0);
        crowd.wake(3, LONG);
        let count = |now| awake(&crowd, now).iter().filter(|awake| **awake).count();
        assert_eq!([LONG, LONG + NEXT, LONG + NEXT * 2].map(count), [1, 2, 3]);
        assert!(crowd.moves(LONG + NEXT * 2));

        // Whoever woke up last falls asleep first.
        let later = LONG * 2;
        crowd.wake(1, later);
        assert_eq!(awake(&crowd, later)[..3], [true, true, false]);
        assert_eq!(awake(&crowd, later + NEXT)[..3], [true, false, false]);
        assert!(!crowd.moves(later * 2));
    }

    #[test]
    fn the_pointer_wakes_one_up_only_while_it_lies_there() {
        let mut crowd = Crowd::new(1);
        for place in [0, 5] {
            crowd.point(Some(place), LONG);
            assert!(crowd.look(place, LONG).is_awake);
        }
        crowd.point(None, LONG);
        assert_eq!(
            awake(&crowd, LONG)[..6],
            [true, false, false, false, false, false]
        );
    }

    #[test]
    fn nothing_jumps_when_somebody_changes_its_mind_halfway() {
        let mut crowd = Crowd::new(0);
        crowd.point(Some(4), LONG);
        let halfway = LONG + CALM / 4;
        let seen = crowd.look(4, halfway).opacity;
        assert!(seen > PALE && seen < 1.);
        crowd.point(None, halfway);
        assert!((crowd.look(4, halfway).opacity - seen).abs() < 0.001);
    }

    #[test]
    fn joy_goes_through_everybody_and_ends() {
        let mut crowd = Crowd::new(MEMBERS.len());
        crowd.cheer(LONG);
        let soon = LONG + Duration::from_millis(100);
        assert!(crowd.mark(soon).height > 0.1);
        assert!(crowd.look(MEMBERS.len() - 1, soon).height <= 0.);
        let end = crowd.rests_from;
        assert!((0..MEMBERS.len()).all(|place| crowd.look(place, end) == Look::still(true)));
    }

    #[test]
    fn the_mark_opens_its_eyes_and_shuts_them_now_and_then() {
        let sees = |beat| Idle::at(beat, Mood::Calm).mark_is_awake;
        assert!(!sees(0) && sees(4) && !sees(20) && sees(21));
        assert!(!Idle::at(100, Mood::Asleep).mark_is_awake);
        let looks: HashSet<_> = (0..20)
            .map(|beat| Idle::at(beat, Mood::Waits).mark_looks_right)
            .collect();
        assert_eq!(looks.len(), 2, "it looks both ways");
    }
}
