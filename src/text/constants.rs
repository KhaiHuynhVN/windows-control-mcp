use std::ops::RangeInclusive;

pub const COMBINING_MARKS: RangeInclusive<char> = '\u{0300}'..='\u{036F}';

pub const VOWEL_SHAPE_MARKS: [char; 3] = ['\u{0302}', '\u{0306}', '\u{031B}'];

pub const LETTERS_WITH_FIXED_STROKE: [(char, char); 4] =
    [('đ', 'd'), ('Đ', 'D'), ('ø', 'o'), ('Ø', 'O')];

pub const SCRIPTS_WITHOUT_SPACES: [RangeInclusive<char>; 7] = [
    '\u{0E00}'..='\u{0EFF}',
    '\u{1000}'..='\u{109F}',
    '\u{1780}'..='\u{17FF}',
    '\u{2E80}'..='\u{9FFF}',
    '\u{AC00}'..='\u{D7AF}',
    '\u{F900}'..='\u{FAFF}',
    '\u{20000}'..='\u{3FFFF}',
];

pub const PLACE_OF_EMBEDDED_OBJECT: char = '\u{FFFC}';

pub const INVISIBLE_CHARACTERS: [RangeInclusive<char>; 4] = [
    '\u{200B}'..='\u{200F}',
    '\u{202A}'..='\u{202E}',
    '\u{2060}'..='\u{2064}',
    '\u{FEFF}'..='\u{FEFF}',
];
