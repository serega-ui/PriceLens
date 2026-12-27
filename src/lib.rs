mod conversion;
mod discount;
pub use discount::{Offer, PriceRole};
mod ocr;
pub use ocr::{OcrReport, OcrRun, OcrSession};
mod official;
mod render;

pub use conversion::cache::{RateCache, Refresh};
pub use conversion::{DirectRates, ExactAmount, Rate};
pub use official::Bank;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Currency {
    KZT,
    RUB,
    USD,
}

#[derive(Debug, PartialEq)]
pub struct Amount {
    /// Hundredths of the source currency.
    pub minor: u64,
    pub currency: Currency,
}

#[derive(Debug, PartialEq)]
pub enum Warning {
    FaintDigit,
    FaintText,
    CorrectedZero,
    LowConfidence,
}

impl Warning {
    fn confidence(score: i32) -> Option<Self> {
        (score < 70).then_some(Self::LowConfidence)
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Self::FaintText => "бледный символ",
            Self::FaintDigit => "бледная цифра",
            Self::CorrectedZero => "О прочитана как 0",
            Self::LowConfidence => "низкая уверенность OCR",
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Reading {
    pub amount: Amount,
    pub warning: Option<Warning>,
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "⚠ Проверьте сумму ({})", self.reason())
    }
}

impl std::fmt::Display for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.amount.fmt(f)?;
        if let Some(warning) = &self.warning {
            write!(f, "  {warning}")?;
        }
        Ok(())
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.minor / 100)?;
        if !self.minor.is_multiple_of(100) {
            write!(f, ".{:02}", self.minor % 100)?;
        }
        write!(f, " {:?}", self.currency)
    }
}

fn amount(number: &str, currency: Currency) -> Option<Amount> {
    let (whole, fraction) = match number.rsplit_once(['.', ',']) {
        Some((integer, decimals)) if decimals.len() <= 2 => (integer, decimals),
        _ => (number, "00"),
    };
    let mut groups = whole.split(['.', ',']);
    let leading = groups.next()?;
    if leading.is_empty()
        || (leading.len() > 3 && leading.len() != whole.len())
        || groups.any(|group| group.len() != 3)
    {
        return None;
    }
    let whole = whole.replace(['.', ','], "");
    if !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || !(1..=2).contains(&fraction.len())
    {
        return None;
    }
    let cents = fraction.parse::<u64>().ok()? * if fraction.len() == 1 { 10 } else { 1 };
    Some(Amount {
        minor: whole
            .parse::<u64>()
            .ok()?
            .checked_mul(100)?
            .checked_add(cents)?,
        currency,
    })
}

// Binary ₸ references. Each row describes a crossbar, a gap or the stem.
const TENGE: &[&[u8]] = &[
    b"=-=||||||",
    b"=--=|||||||||",
    b"=---=|||||||||",
    b"==-==||||||||",
    b"==--==||||||||||||||",
    b"==---=||||||||||||",
    b"==---===||||||||||||||",
    b"===---===||||||||||||||",
    b"===--===||||||||||||||",
];

struct Crop<'a, S = &'a OcrSession> {
    session: S,
    pixels: &'a [u8],
    width: usize,
    preview: bool,
    discount: bool,
}

impl<S> Crop<'_, S> {
    fn preview_top(&self, mut top: usize, bottom: usize, columns: std::ops::Range<usize>) -> usize {
        let peak = |y: usize| {
            columns
                .clone()
                .map(|x| self.pixels[y * self.width + x])
                .max()
                .unwrap_or(0)
        };
        if peak(top) < 180 && peak(bottom - 1) >= 180 {
            for _ in 0..2 {
                if top == 0 || !(80..128).contains(&peak(top - 1)) {
                    break;
                }
                top -= 1;
            }
        }
        top
    }

    fn ink(&self, x: usize, y: usize) -> bool {
        self.pixels[y * self.width + x] >= 128
    }

    fn rows_at(&self, py: usize, columns: std::ops::Range<usize>) -> Option<(usize, usize)> {
        let blank = |y| !columns.clone().any(|x| self.ink(x, y));
        if blank(py) {
            return None;
        }
        let height = self.pixels.len() / self.width;
        let top = (0..py).rev().find(|&y| blank(y)).map_or(0, |y| y + 1);
        let bottom = (py..height).find(|&y| blank(y)).unwrap_or(height);
        Some((top, bottom))
    }

    fn matches(&self, x: usize, y: usize, w: usize, sample: &[u8]) -> bool {
        sample.iter().enumerate().all(|(dy, kind)| {
            let count = (0..w).filter(|dx| self.ink(x + dx, y + dy)).count();
            match kind {
                b'=' => count * 4 >= w * 3,
                b'-' => count <= w / 6,
                _ => count * 2 <= w && (w / 3..=2 * w / 3).any(|dx| self.ink(x + dx, y + dy)),
            }
        })
    }

    // Wide thousands spaces can make OCR insert a phantom digit. Keep the
    // original spacing if a short glyph (decimal point or comma) is present.
    fn narrow_group_spaces(&self, columns: &mut Vec<usize>, top: usize, h: usize) {
        let mut gaps = Vec::new();
        let mut previous_end = 0;
        let mut ink = columns
            .iter()
            .enumerate()
            .filter(|&(_, &x)| (top..top + h).any(|y| self.ink(x, y)))
            .map(|(i, _)| i)
            .peekable();
        while let Some(start) = ink.next() {
            let mut end = start + 1;
            while ink.next_if_eq(&end).is_some() {
                end += 1;
            }
            if !(top..top + h / 2).any(|y| columns[start..end].iter().any(|&x| self.ink(x, y))) {
                return;
            }
            if previous_end > 0 && start - previous_end >= (h / 3).max(3) {
                gaps.push(previous_end + (h / 5).max(1)..start);
            }
            previous_end = end;
        }
        for gap in gaps.into_iter().rev() {
            columns.drain(gap);
        }
    }
}

impl Crop<'_> {
    fn read(
        &self,
        left: usize,
        right: usize,
        y: usize,
        h: usize,
        mode: ocr::Mode,
    ) -> Option<ocr::Text> {
        let scale = match h {
            ..=12 => 3,
            13..=22 => 4,
            _ => 2,
        };
        let started = self.session.start_stage();
        let mut columns: Vec<_> = (left..right).collect();
        if matches!(mode, ocr::Mode::Number) {
            self.narrow_group_spaces(&mut columns, y, h);
        }
        self.session.finish_stage(started, |r| &mut r.preparation);
        self.read_columns(&columns, y, h, scale, mode)
    }

    fn read_columns(
        &self,
        columns: &[usize],
        y: usize,
        h: usize,
        scale: usize,
        mode: ocr::Mode,
    ) -> Option<ocr::Text> {
        let started = self.session.start_stage();
        let width = (columns.len() + 6) * scale;
        let mut image = vec![255; width * (h + 6) * scale];
        for row in 0..h * scale {
            for col in 0..columns.len() * scale {
                let v = self.pixels[(y + row / scale) * self.width + columns[col / scale]];
                image[(row + 3 * scale) * width + 3 * scale + col] = 255 - v;
            }
        }
        self.session.finish_stage(started, |r| &mut r.preparation);
        self.session.read(&image, width, mode)
    }
}

/// Row-major grayscale pixels and a pointer relative to the crop.
pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub pointer: (usize, usize),
}

#[derive(Clone)]
struct Candidate {
    left: usize,
    right: usize,
    first: usize,
    height: usize,
    max_gap: usize,
    gaps: Vec<(usize, usize)>,
    clipped: bool,
}

impl Frame {
    pub fn height(&self) -> usize {
        self.pixels.len().checked_div(self.width).unwrap_or(0)
    }

    /// Distances from the pointer to the top and exclusive bottom of the frame.
    pub fn vertical_span(&self) -> (usize, usize) {
        let above = self.pointer.1;
        (above, self.height().saturating_sub(above))
    }

    /// Keep a tight copy for detecting changes under a stationary pointer.
    /// Include enough background to catch new digits next to the old ones.
    pub fn price_region(&self) -> Option<Frame> {
        let group = self.watched_candidate()?;
        if group.clipped {
            return None;
        }
        let padding = (group.max_gap + 1).max(6);
        let left = group.left.saturating_sub(padding);
        let right = (group.right + padding).min(self.width);
        let top = group.first - 1;
        let bottom = group.first + group.height + 1;
        let pixels = self.pixels[top * self.width..bottom * self.width]
            .chunks_exact(self.width)
            .flat_map(|row| row[left..right].iter().copied())
            .collect();
        Some(Frame {
            width: right - left,
            pointer: (self.pointer.0 - left, self.pointer.1 - top),
            pixels,
        })
    }

    /// Ask for one larger capture only if the group under the pointer could be incomplete.
    pub fn with_context(self, expand: impl FnOnce() -> Option<Frame>) -> Option<Frame> {
        let group = self.watched_candidate()?;
        if group.clipped {
            expand()
        } else if self.stacked_edge(&group) {
            // The hovered price is complete even if the neighbouring
            // line cannot be captured at the edge of the Steam window.
            expand().or(Some(self))
        } else {
            Some(self)
        }
    }

    pub fn recognize(&self) -> Option<Amount> {
        self.reading().map(|r| r.amount)
    }

    pub fn reading(&self) -> Option<Reading> {
        self.reading_with(&OcrSession::default())
    }

    fn reading_with(&self, session: &OcrSession) -> Option<Reading> {
        self.read_candidate(self.candidate()?, Some(self.pointer.0), session)
    }

    fn read_candidate(
        &self,
        group: Candidate,
        pointer_x: Option<usize>,
        session: &OcrSession,
    ) -> Option<Reading> {
        let Candidate {
            left,
            right,
            first,
            height,
            gaps,
            clipped,
            ..
        } = group;
        if clipped {
            return None;
        }

        let adjusted = self.level_preview(left, right, first, height, left);
        let crop = Crop {
            session,
            pixels: adjusted.as_deref().unwrap_or(&self.pixels),
            width: self.width,
            preview: adjusted.is_some(),
            discount: pointer_x.is_none(),
        };
        let caption = gaps
            .iter()
            .find(|&&(end, _)| crop.caption(left, end, first, height));
        if caption.is_none()
            && let Some(price) = crop.price(left, right, first, height).ok()?
        {
            return Some(price);
        }
        let px = pointer_x?;
        let caption = caption.or_else(|| {
            gaps.iter()
                .take(2)
                .find(|&&(end, _)| crop.read_caption(left, end, first, height))
        });
        let left = if let Some(&(_, start)) = caption {
            if px < start {
                return None;
            }
            if let Some(price) = crop.price(start, right, first, height).ok()? {
                return Some(price);
            }
            if let Some(&(end, unit)) = gaps.last()
                && end > start
                && let Some(label) = crop.currency_code(unit, right, first, height)
                && let Some(price) = crop.labeled_price(start, right, first, height, label)
            {
                return Some(price);
            }
            start
        } else {
            left
        };
        // A space may separate prices, groups of digits or a label.
        // Split only when both sides are complete prices.
        for (a, b) in gaps.into_iter().filter(|&(a, _)| a > left) {
            if let Some(lhs) = crop.label(left, a, first, height)
                && lhs.currency.is_some()
                && let Some(rhs) = crop.label(b, right, first, height)
                && rhs.currency.is_some()
                && let Some(before) = crop.labeled_price(left, a, first, height, lhs)
                && let Some(after) = crop.labeled_price(b, right, first, height, rhs)
            {
                return if px < a {
                    Some(before)
                } else if px >= b {
                    Some(after)
                } else {
                    None
                };
            }
        }
        None
    }

    // Expanded store previews shade the top of the price. Recover the
    // contrast of each row without brightening the crossed-out neighbour.
    fn level_preview(
        &self,
        left: usize,
        right: usize,
        top: usize,
        h: usize,
        adjust_left: usize,
    ) -> Option<Vec<u8>> {
        let rows = self.pixels.chunks_exact(self.width).skip(top).take(h);
        let peaks: Vec<_> = rows
            .map(|row| *row[left..right].iter().max().unwrap())
            .collect();
        if h < 6
            || peaks[0] >= 180
            || peaks[h - 1] < 210
            || peaks.contains(&0)
            || peaks.windows(2).any(|p| p[0].saturating_sub(p[1]) > 20)
        {
            return None;
        }
        let mut pixels = self.pixels.clone();
        for (dy, peak) in peaks.into_iter().enumerate() {
            let offset = (top + dy) * self.width;
            for value in &mut pixels[offset + adjust_left..offset + right] {
                let leveled = u16::from(*value) * 255 / u16::from(peak);
                *value = leveled.min(255) as u8;
            }
        }
        Some(pixels)
    }

    fn candidate(&self) -> Option<Candidate> {
        self.candidate_at(self.pointer)
    }

    fn candidate_at(&self, (px, py): (usize, usize)) -> Option<Candidate> {
        let width = self.width;
        let pixels = &self.pixels;
        if pixels.is_empty() || width == 0 || !pixels.len().is_multiple_of(width) {
            return None;
        }
        let height = pixels.len() / width;
        let crop = Crop {
            session: (),
            pixels,
            width,
            preview: false,
            discount: false,
        };
        if px >= width || py >= height {
            return None;
        }

        let local = px.saturating_sub(14)..(px + 15).min(width);
        let line = crop.rows_at(py, 0..width)?;
        // A discount badge or artwork may fill the full height of the crop.
        // Keep the full line for short labels and decimal separators.
        let local_line = crop
            .rows_at(py, local.clone())
            .filter(|(t, b)| line.1 - line.0 > 2 * (b - t));
        let (top, bottom) = local_line.unwrap_or(line);
        let h = bottom - top;
        // A bright sale price can be just a few pixels from a dim crossed-out price.
        let bright = (top..bottom).any(|y| local.clone().any(|x| pixels[y * width + x] > 210));
        let mut peaks: Vec<_> = (0..width)
            .map(|x| {
                (top..bottom)
                    .map(|y| pixels[y * width + x])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        if bright {
            // A narrow line around compact digits may clip the upper end of
            // the diagonal stroke. Extend only the stroke search, not the OCR.
            let pad = if local_line.is_some() {
                h.div_ceil(3)
            } else {
                0
            };
            let extra_rows =
                (top.saturating_sub(pad)..top).chain(bottom..(bottom + pad).min(height));
            // Antialiasing can split a diagonal strike-through at the normal
            // ink threshold. Join its dim columns only between dark margins.
            let mut start = 0;
            let mut dark_left = false;
            for x in 0..=width {
                let peak = if x == width {
                    255 // End the last run without assuming a dark margin.
                } else {
                    extra_rows
                        .clone()
                        .fold(peaks[x], |v, y| v.max(pixels[y * width + x]))
                };
                if (64..175).contains(&peak) {
                    continue;
                }
                let crossed_out = x - start > h && dark_left && peak < 64;
                dark_left = peak < 64;
                let solid = local_line.is_some()
                    && x - start >= (h / 2).max(1)
                    && (top..bottom).all(|y| (start..x).all(|i| crop.ink(i, y)));
                if crossed_out || solid {
                    peaks[start..x].fill(0);
                }
                start = x + 1;
            }
        }
        // A compact 11px price can lose two rows under the preview shadow.
        // Keep its seven-pixel thousands space even over a narrow digit.
        let max_gap = if bright && (9..=10).contains(&h) {
            7
        } else {
            h * 2 / 3
        };
        let mut columns = (0..width).filter(|&x| peaks[x] >= 128).peekable();
        while let Some(left) = columns.next() {
            let mut gaps = Vec::new();
            let mut right = left + 1;
            while let Some(x) = columns.next_if(|&x| x - right <= max_gap) {
                if x - right >= 2 {
                    gaps.push((right, x));
                }
                right = x + 1;
            }
            if (left..right).contains(&px) {
                let (first, end) = crop.rows_at(py, left..right)?;
                let first = crop.preview_top(first, end, left..right);
                let height = end - first;
                gaps.retain(|(a, b)| b - a >= height / 3);
                // Allow for blank columns between a prefix and the dollar sign.
                let margin = (height / 5).clamp(4, 6);
                let clipped = left < margin
                    || width - right < margin
                    || first == 0
                    || end == pixels.len() / width;
                return Some(Candidate {
                    left,
                    right,
                    first,
                    height,
                    max_gap,
                    gaps,
                    clipped,
                });
            }
        }
        None
    }
}

const LABELS: &[(&str, Currency)] = &[
    ("₸", Currency::KZT),
    ("KZT", Currency::KZT),
    ("тг.", Currency::KZT),
    ("тг", Currency::KZT),
    ("тенге", Currency::KZT),
    ("₽", Currency::RUB),
    ("RUB", Currency::RUB),
    ("руб.", Currency::RUB),
    ("руб", Currency::RUB),
    ("US$", Currency::USD),
    ("USD", Currency::USD),
    ("$", Currency::USD),
];

#[derive(Clone, Copy)]
struct LabelMatch {
    x: usize,
    width: usize,
    // A matched exclusion must prevent the full-line OCR fallback.
    currency: Option<Currency>,
}

struct Sample {
    currency: Option<Currency>,
    width: usize,
    rows: Vec<Vec<bool>>,
}

const SAMPLE_SIZES: std::ops::RangeInclusive<i32> = 12..=42;
const CAPTION_MISMATCH_LIMIT: usize = 80;

fn samples() -> &'static [Sample] {
    static CACHE: std::sync::OnceLock<Vec<Sample>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let mut samples = vec![];
        // Match the whole suffix before OCR can turn e.g. "5 S$" into "55 $".
        // The longer US$ sample takes precedence over S$.
        let excluded = ('A'..='Z')
            .map(|letter| format!("{letter}$"))
            .chain(["CDN$", "HK$", "NZ$", "CA$", "AU$", "NT$", "Т", "Р"].map(String::from))
            .collect::<Vec<_>>();
        for size in SAMPLE_SIZES {
            for (label, currency) in LABELS
                .iter()
                .map(|&(s, c)| (s, Some(c)))
                .chain(excluded.iter().map(|s| (s.as_str(), None)))
            {
                samples.extend(Sample::render(label, size, currency));
            }
        }
        samples
    })
}

impl Sample {
    // Binary pixel mismatches per thousand.
    fn mismatch(&self, crop: &Crop<'_>, x: usize, y: usize) -> usize {
        let mut errors = 0;
        for (dy, row) in self.rows.iter().enumerate() {
            errors += row
                .iter()
                .enumerate()
                .filter(|&(dx, &v)| v != crop.ink(x + dx, y + dy))
                .count();
        }
        errors * 1000 / (self.width * self.rows.len())
    }

    fn render(label: &str, size: i32, currency: Option<Currency>) -> Option<Self> {
        let (pixels, width) = render::render(label, size)?;
        let crop = Crop {
            session: (),
            pixels: &pixels,
            width,
            preview: false,
            discount: false,
        };
        let height = pixels.len() / width;
        let mut xs = (0..width).filter(|&x| (0..height).any(|y| crop.ink(x, y)));
        let left = xs.next()?;
        let right = xs.next_back().unwrap_or(left) + 1;
        let top = pixels.iter().position(|&v| v >= 128).unwrap() / width;
        let bottom = pixels.iter().rposition(|&v| v >= 128).unwrap() / width + 1;
        let rows = (top..bottom)
            .map(|y| (left..right).map(|x| crop.ink(x, y)).collect())
            .collect();
        Some(Sample {
            currency,
            width: right - left,
            rows,
        })
    }
}

impl Crop<'_> {
    // Only strip a known caption. A generic split could drop thousands
    // digits or a prefix of an unsupported currency.
    fn read_caption(&self, left: usize, end: usize, top: usize, h: usize) -> bool {
        if end - left > h * 2 {
            // Longer captions end with a colon, with a blank row between dots.
            let mut rows = (top..top + h).filter(|&y| self.ink(end - 1, y));
            if !rows
                .clone()
                .zip(rows.by_ref().skip(1))
                .any(|(a, b)| b > a + 1)
            {
                return false;
            }
        }
        self.read(left, end, top, h, ocr::Mode::FullLine)
            .is_some_and(|text| {
                matches!(
                    text.value.as_str(),
                    "От" | "от"
                        | "OT"
                        | "Ot"
                        | "oT"
                        | "ОТ"
                        | "Начальнаяцена:"
                        | "цена:"
                        | "Итого:"
                        | "Баланс:"
                )
            })
    }

    // Bilingual OCR can read KZT as Cyrillic. Require a complete Latin code.
    fn currency_code(&self, x: usize, right: usize, top: usize, h: usize) -> Option<LabelMatch> {
        let code = self.read(x, right, top, h, ocr::Mode::Number)?;
        let currency = match code.value.as_str() {
            "KZT" => Currency::KZT,
            "USD" => Currency::USD,
            "RUB" => Currency::RUB,
            _ => return None,
        };
        Some(LabelMatch {
            x,
            width: right - x,
            currency: Some(currency),
        })
    }

    fn caption(&self, left: usize, end: usize, top: usize, h: usize) -> bool {
        static CAPTIONS: std::sync::OnceLock<Vec<Sample>> = std::sync::OnceLock::new();
        let samples = CAPTIONS.get_or_init(|| {
            SAMPLE_SIZES
                .flat_map(|size| {
                    ["от", "От", "Итого:", "Баланс:", "Начальная цена:", "цена:"]
                        .into_iter()
                        .filter_map(move |text| Sample::render(text, size, None))
                })
                .collect()
        });
        let mut rows = (top..top + h).filter(|&y| (left..end).any(|x| self.ink(x, y)));
        let Some(first) = rows.next() else {
            return false;
        };
        let height = rows.next_back().unwrap_or(first) - first + 1;
        samples.iter().any(|sample| {
            sample.width == end - left
                && sample.rows.len() == height
                && sample.mismatch(self, left, first) < CAPTION_MISMATCH_LIMIT
        })
    }

    fn label(&self, left: usize, right: usize, top: usize, h: usize) -> Option<LabelMatch> {
        let mut best = None;
        // Prefer the longest exact match (тг. over тг).
        let mut limit = 60;
        for sample in samples() {
            let w = sample.width;
            let height = sample.rows.len();
            if height > h || height * 2 < h || w + 3 > right - left {
                continue;
            }
            for x in [left, right - w] {
                let mut ys = (top..top + h).filter(|&y| (x..x + w).any(|col| self.ink(col, y)));
                let Some(y) = ys.next() else { continue };
                if ys.next_back() != Some(y + height - 1) {
                    continue;
                }
                let score = sample.mismatch(self, x, y);
                if score < limit
                    || (score == limit && best.is_some_and(|prev: LabelMatch| w > prev.width))
                {
                    limit = score;
                    best = Some(LabelMatch {
                        x,
                        width: w,
                        currency: sample.currency,
                    });
                }
            }
        }
        if best.is_none() {
            for w in 5..=28.min((right - left).saturating_sub(3)) {
                for x in [left, right - w] {
                    // The comma can extend below the stem. Keep the last digit outside the top bar.
                    let sign_height = (0..h)
                        .rev()
                        .find(|&dy| (x..x + w).any(|col| self.ink(col, top + dy)))
                        .map_or(0, |dy| dy + 1);
                    // Samples from 150% upwards have at least 18 rows. Their
                    // outer bar can lose pixels to antialiasing. Require one
                    // solid row across the sign so it cannot absorb a digit.
                    let solid = |dy| (x..x + w).all(|col| self.ink(col, top + dy));
                    if TENGE.iter().any(|s| {
                        w <= sign_height
                            && s.len() <= sign_height
                            && sign_height <= w * 2
                            && (solid(0)
                                || (self.discount && h == 10 && solid(2))
                                || (s.len() >= 18 && (1..s.len()).any(solid)))
                            && self.matches(x, top, w, s)
                            && (s.len()..sign_height).all(|dy| self.matches(x, top + dy, w, b"|"))
                    }) {
                        best = Some(LabelMatch {
                            x,
                            width: w,
                            currency: Some(Currency::KZT),
                        });
                    }
                }
            }
        }
        best
    }

    fn faint_glyph(&self, start: usize, end: usize, top: usize, h: usize) -> bool {
        // Check each connected run of columns, ignoring small punctuation.
        let mut peak = 0;
        let mut rows = vec![false; h];
        for x in start..=end {
            let mut ink = false;
            if x < end {
                for (dy, row) in rows.iter_mut().enumerate() {
                    let v = self.pixels[(top + dy) * self.width + x];
                    if v >= 128 {
                        ink = true;
                        *row = true;
                        peak = peak.max(v);
                    }
                }
            }
            if !ink && peak != 0 {
                if peak < 175 && rows.iter().filter(|&&v| v).count() * 2 > h {
                    return true;
                }
                rows.fill(false);
                peak = 0;
            }
        }
        false
    }

    fn labeled_price(
        &self,
        left: usize,
        right: usize,
        top: usize,
        h: usize,
        label: LabelMatch,
    ) -> Option<Reading> {
        let currency = label.currency?;
        let (start, end) = if label.x == left {
            (left + label.width, right)
        } else {
            (left, label.x)
        };
        // Exclude descenders of the label from the resized number.
        let mut rows = (top..top + h).filter(|&y| (start..end).any(|x| self.ink(x, y)));
        let first = rows.next()?;
        let height = rows.next_back()? - first + 1;
        // Keep faint top strokes and sharpen compact digits after locating
        // the currency, since sharpening also shifts the label boundary.
        // Compact Steam cards use a wide thousands space. Closing it can
        // turn part of the next digit into an extra 3 or 5. Try natural
        // spacing at 4x first and retain the standard OCR fallback.
        if self.discount && currency == Currency::KZT && matches!(height, 10 | 13) {
            let columns: Vec<_> = (start..end).collect();
            // In bold whole-tenge prices, enlarging the small loops of an
            // eight can make OCR see a six. Compare two scales on that row.
            let scales: &[usize] = if h == 13 && height == h {
                &[4, 2]
            } else {
                &[4]
            };
            if let Some((_, price)) = scales
                .iter()
                .filter_map(|&scale| {
                    let text =
                        self.read_columns(&columns, first, height, scale, ocr::Mode::Number)?;
                    let price = text
                        .with_currency(currency, || self.faint_glyph(start, end, first, height))?;
                    Some((text.confidence, price))
                })
                .max_by_key(|(confidence, _)| *confidence)
            {
                return Some(price);
            }
        }
        let digits = if self.preview && h <= 11 {
            let started = self.session.start_stage();
            let pixels = self
                .pixels
                .chunks_exact(self.width)
                .skip(top)
                .take(h)
                .flat_map(|row| {
                    row[start..end]
                        .iter()
                        .map(|&v| (u16::from(v).pow(2) / 255) as u8)
                })
                .collect::<Vec<_>>();
            let number = Crop {
                session: self.session,
                pixels: &pixels,
                width: end - start,
                preview: false,
                discount: false,
            };
            self.session.finish_stage(started, |r| &mut r.preparation);
            number.read(0, end - start, 0, h, ocr::Mode::Number)?
        } else {
            self.read(start, end, first, height, ocr::Mode::Number)?
        };
        digits.with_currency(currency, || self.faint_glyph(start, end, first, height))
    }

    // A matched exclusion rules out all retries, including caption OCR.
    fn price(
        &self,
        left: usize,
        right: usize,
        top: usize,
        h: usize,
    ) -> Result<Option<Reading>, ExcludedLabel> {
        match self.label(left, right, top, h) {
            Some(LabelMatch { currency: None, .. }) => Err(ExcludedLabel),
            Some(label) => Ok(self.labeled_price(left, right, top, h, label)),
            None => Ok(self.full_line_price(left, right, top, h)),
        }
    }

    fn full_line_price(&self, left: usize, right: usize, top: usize, h: usize) -> Option<Reading> {
        let text = self.read(left, right, top, h, ocr::Mode::FullLine)?;
        for &(label, currency) in LABELS {
            if let Some(number) = text
                .value
                .strip_prefix(label)
                .or_else(|| text.value.strip_suffix(label))
            {
                return Some(Reading {
                    amount: amount(number, currency)?,
                    warning: if self.faint_glyph(left, right, top, h) {
                        Some(Warning::FaintText)
                    } else {
                        Warning::confidence(text.confidence)
                    },
                });
            }
        }
        None
    }
}

struct ExcludedLabel;

// Only correct O inside a number after independently matching the currency.
impl ocr::Text {
    fn with_currency(&self, currency: Currency, faint: impl FnOnce() -> bool) -> Option<Reading> {
        if self.value.starts_with('O') || self.value.ends_with('O') {
            return None;
        }
        let amount = amount(&self.value.replace('O', "0"), currency)?;
        let warning = if self.value.contains('O') {
            Some(Warning::CorrectedZero)
        } else if faint() {
            Some(Warning::FaintDigit)
        } else {
            Warning::confidence(self.confidence)
        };
        Some(Reading { amount, warning })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matched_currency_allows_only_internal_zero_correction_and_preserves_warning_priority() {
        let read = |value: &str, confidence, faint| {
            ocr::Text {
                value: value.into(),
                confidence,
            }
            .with_currency(Currency::RUB, || faint)
        };
        assert_eq!(read("O15", 90, false), None);
        assert_eq!(read("15O", 90, false), None);
        let corrected = read("1O5", 69, true).unwrap();
        assert_eq!(corrected.amount.minor, 10500);
        assert_eq!(corrected.warning, Some(Warning::CorrectedZero));
        assert_eq!(
            read("105", 69, true).unwrap().warning,
            Some(Warning::FaintDigit)
        );
        assert_eq!(
            read("105", 69, false).unwrap().warning,
            Some(Warning::LowConfidence)
        );
        assert_eq!(read("105", 70, false).unwrap().warning, None);
    }
}
