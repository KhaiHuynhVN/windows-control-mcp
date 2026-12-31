pub struct LetterEdge {
    reach: usize,
}

impl LetterEdge {
    const REACH_PER_LETTER_HEIGHT: f64 = 0.2;
    const SPREADING_ROUNDS: usize = 2;
    const STEEPNESS: u32 = 16;
    const DARKEST: u32 = 191;
    const FINENESS: u16 = 257;

    pub fn for_letters_of_height(height: i32) -> Self {
        let reach = f64::from(height) * Self::REACH_PER_LETTER_HEIGHT;
        Self {
            reach: reach.round() as usize,
        }
    }

    pub const fn thickness(&self) -> i32 {
        (self.reach * Self::SPREADING_ROUNDS) as i32
    }

    pub fn darkness_around(&self, letters: &[u8], width: usize) -> Vec<u8> {
        let mut ink: Vec<u16> = letters
            .iter()
            .map(|&letter| u16::from(letter) * Self::FINENESS)
            .collect();
        self.spread_sideways(&mut ink, width);
        (0..Self::SPREADING_ROUNDS)
            .fold(ink, |ink, _| self.spread_up_and_down(&ink, width))
            .into_iter()
            .map(|ink| {
                let darkness = u32::from(ink) * Self::STEEPNESS / u32::from(Self::FINENESS);
                darkness.min(Self::DARKEST) as u8
            })
            .collect()
    }

    fn spread_sideways(&self, ink: &mut [u16], width: usize) {
        let first_column = self.reach + 1;
        let mut ink_before = vec![0; width + self.span()];
        ink.chunks_exact_mut(width).for_each(|row| {
            (0..Self::SPREADING_ROUNDS).for_each(|_| {
                let mut total = 0;
                ink_before[first_column..]
                    .iter_mut()
                    .zip(row.iter())
                    .for_each(|(ink_before, &ink)| {
                        total += u32::from(ink);
                        *ink_before = total;
                    });
                ink_before[first_column + width..].fill(total);
                row.iter_mut()
                    .zip(ink_before[self.span()..].iter().zip(&ink_before))
                    .for_each(|(ink, (end, start))| *ink = self.average(end - start));
            });
        });
    }

    fn spread_up_and_down(&self, ink: &[u16], width: usize) -> Vec<u16> {
        let row_at = |index: usize| ink.chunks_exact(width).nth(index);
        let mut sums = vec![0; width];
        let mut spread_ink = vec![0; ink.len()];
        (0..self.reach)
            .filter_map(row_at)
            .for_each(|row| Self::add(&mut sums, row));
        spread_ink
            .chunks_exact_mut(width)
            .enumerate()
            .for_each(|(index, spread_row)| {
                if let Some(coming_row) = row_at(index + self.reach) {
                    Self::add(&mut sums, coming_row);
                }
                spread_row
                    .iter_mut()
                    .zip(&sums)
                    .for_each(|(ink, &sum)| *ink = self.average(sum));
                if let Some(leaving_row) = index.checked_sub(self.reach).and_then(row_at) {
                    Self::subtract(&mut sums, leaving_row);
                }
            });
        spread_ink
    }

    fn add(sums: &mut [u32], row: &[u16]) {
        sums.iter_mut()
            .zip(row)
            .for_each(|(sum, &ink)| *sum += u32::from(ink));
    }

    fn subtract(sums: &mut [u32], row: &[u16]) {
        sums.iter_mut()
            .zip(row)
            .for_each(|(sum, &ink)| *sum -= u32::from(ink));
    }

    const fn average(&self, sum: u32) -> u16 {
        let share_of_one = (1 << u16::BITS) / self.span() as u32;
        ((sum * share_of_one) >> u16::BITS) as u16
    }

    const fn span(&self) -> usize {
        2 * self.reach + 1
    }
}
