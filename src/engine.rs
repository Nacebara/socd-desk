// The same transition tables are exercised on the host by tools/check.py.
pub const LAST: [[u8; 4]; 5] = [
    [1, 0, 2, 0],
    [1, 0, 4, 1],
    [3, 2, 2, 0],
    [3, 2, 3, 1],
    [4, 2, 4, 1],
];
pub const PHYSICAL: [u8; 5] = [0, 1, 2, 3, 3];
pub const OUTPUT_LAST: [u8; 5] = [0, 1, 2, 1, 2];
pub const OUTPUT_NEUTRAL: [u8; 5] = [0, 1, 2, 0, 0];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Off,
    #[default]
    Last,
    Neutral,
}
impl Mode {
    pub fn from_value(value: u16) -> Option<Self> {
        [Self::Off, Self::Last, Self::Neutral]
            .get(usize::from(value))
            .copied()
    }
}

#[derive(Default, Copy, Clone)]
pub struct Pair {
    state: u8,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Pass,
    Eat,
    Emit { release: u8, press: u8 },
}

impl Pair {
    pub fn physical(self) -> u8 {
        PHYSICAL[self.state as usize]
    }
    pub fn output(self, mode: Mode) -> u8 {
        match mode {
            Mode::Off => 0,
            Mode::Last => OUTPUT_LAST[self.state as usize],
            Mode::Neutral => OUTPUT_NEUTRAL[self.state as usize],
        }
    }
    pub fn next(&mut self, side: usize, up: bool, mode: Mode) -> Plan {
        if mode == Mode::Off {
            return Plan::Pass;
        }
        let bit = 1 << side;
        let held = self.physical();
        let old = self.output(mode);
        self.state = LAST[self.state as usize][side * 2 + up as usize];
        let new = self.output(mode);
        let release = old & !new;
        let press = new & !old;
        if (up && held & bit == 0)
            || (up && release == bit && press == 0)
            || (!up && press == bit && release == 0)
            || (!up && old == new && new & bit != 0)
        {
            Plan::Pass
        } else if release | press == 0 {
            Plan::Eat
        } else {
            Plan::Emit { release, press }
        }
    }
    pub fn reset(&mut self, mode: Mode) -> u8 {
        let release = self.output(mode);
        *self = Self::default();
        release
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Default)]
    struct Ref {
        order: Vec<usize>,
        output: u8,
    }
    fn check(mut p: Pair, mut r: Ref, event: usize, mode: Mode) -> (Pair, Ref) {
        let side = event / 2;
        let up = event % 2 == 1;
        if up {
            r.order.retain(|&s| s != side);
        } else if !r.order.contains(&side) {
            r.order.push(side);
        }
        let old = r.output;
        match p.next(side, up, mode) {
            Plan::Pass if up => r.output &= !(1 << side),
            Plan::Pass => r.output |= 1 << side,
            Plan::Eat => {}
            Plan::Emit { release, press } => {
                assert_eq!(release & !old, 0);
                r.output &= !release;
                assert_eq!(r.output & press, 0);
                r.output |= press;
            }
        }
        let expected = if mode == Mode::Neutral && r.order.len() == 2 {
            0
        } else {
            r.order.last().map_or(0, |&i| 1 << i)
        };
        assert_eq!(r.output, expected);
        assert!(r.output.count_ones() <= 1);
        assert_eq!(
            p.physical(),
            r.order.iter().fold(0, |bits, &i| bits | 1 << i)
        );
        (p, r)
    }
    #[test]
    fn exhaustive() {
        fn walk(p: Pair, r: Ref, depth: u8, mode: Mode) {
            let mut lost = p;
            assert_eq!(r.output & !lost.reset(mode), 0);
            assert_eq!(lost.physical(), 0);
            if depth == 0 {
                return;
            }
            for event in 0..4 {
                let (p, r) = check(p, r.clone(), event, mode);
                walk(p, r, depth - 1, mode);
            }
        }
        for mode in [Mode::Last, Mode::Neutral] {
            walk(Pair::default(), Ref::default(), 9, mode);
        }
    }
    #[test]
    fn long_stream_with_lost_edges() {
        let mut seed = 0x926f1458u32;
        for mode in [Mode::Last, Mode::Neutral] {
            let (mut p, mut r) = (Pair::default(), Ref::default());
            for _ in 0..100_000 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if seed.is_multiple_of(83) {
                    assert_eq!(r.output & !p.reset(mode), 0);
                    r = Ref::default();
                } else {
                    (p, r) = check(p, r, (seed % 4) as usize, mode);
                }
            }
        }
    }
}
