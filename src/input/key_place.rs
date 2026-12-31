#[derive(Clone, Copy, Debug)]
pub struct KeyPlace {
    finger: u8,
    across: f64,
    down: f64,
}

impl KeyPlace {
    const FINGERS_ALONG_ROW: [u8; 13] = [0, 1, 2, 3, 3, 6, 6, 7, 8, 9, 9, 9, 9];
    const LAST_LEFT_FINGER: u8 = 3;
    const THUMB: u8 = 5;
    const ROWS: [(u16, u16, f64); 4] = [
        (0x02, 0x0D, 1.0),
        (0x10, 0x1B, 1.5),
        (0x1E, 0x28, 1.75),
        (0x2C, 0x35, 2.25),
    ];
    const KEYS_BESIDE_ROWS: [(u16, Self); 6] = [
        (0x39, Self::at(Self::THUMB, 6.5, 4.0)),
        (0x1C, Self::at(9, 13.25, 2.0)),
        (0x0E, Self::at(9, 13.5, 0.0)),
        (0x2B, Self::at(9, 13.5, 1.0)),
        (0x0F, Self::at(0, 0.25, 1.0)),
        (0x29, Self::at(0, 0.0, 0.0)),
    ];
    const FAR_CORNER: Self = Self::at(9, 13.5, 2.0);

    pub fn of(scan_code: u16) -> Self {
        let in_row = Self::ROWS
            .iter()
            .enumerate()
            .find(|(_, (first, last, _))| (*first..=*last).contains(&scan_code))
            .map(|(row, (first, _, start))| {
                let position = scan_code - first;
                Self::at(
                    Self::FINGERS_ALONG_ROW[usize::from(position)],
                    start + f64::from(position),
                    row as f64,
                )
            });
        in_row
            .or_else(|| {
                Self::KEYS_BESIDE_ROWS
                    .iter()
                    .find(|(code, _)| *code == scan_code)
                    .map(|&(_, place)| place)
            })
            .unwrap_or(Self::FAR_CORNER)
    }

    pub const fn is_for_left_hand(self) -> bool {
        self.finger <= Self::LAST_LEFT_FINGER
    }

    pub const fn is_in_top_row(self) -> bool {
        self.down == 0.0
    }

    pub const fn is_for_same_finger_as(self, other: Self) -> bool {
        self.finger == other.finger
    }

    pub const fn is_for_same_hand_as(self, other: Self) -> bool {
        let is_thumb_involved = self.finger == Self::THUMB || other.finger == Self::THUMB;
        !is_thumb_involved && self.is_for_left_hand() == other.is_for_left_hand()
    }

    pub fn distance_to(self, other: Self) -> f64 {
        (self.across - other.across).hypot(self.down - other.down)
    }

    const fn at(finger: u8, across: f64, down: f64) -> Self {
        Self {
            finger,
            across,
            down,
        }
    }
}
