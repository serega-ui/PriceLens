use crate::{Amount, Candidate, ExactAmount, Frame, OcrSession, Reading};
use std::ops::Range;

// Peak grayscale value of the dim text and strike on Steam's dark cards.
const INK: u8 = 146;

#[derive(Debug, PartialEq)]
pub enum PriceRole {
    Before,
    After,
}

#[derive(Debug, PartialEq)]
pub enum Offer {
    Recovered {
        reading: Reading,
        role: PriceRole,
        percent: u8,
        calculated: ExactAmount,
        savings: ExactAmount,
    },
    Single(Reading),
    Discount {
        before: Reading,
        after: Reading,
        savings: Amount,
    },
}

impl Offer {
    pub fn from_percent(reading: Reading, role: PriceRole, percent: u8) -> Self {
        if !(1..=100).contains(&percent) || (percent == 100 && role == PriceRole::After) {
            return Self::Single(reading);
        }
        let remaining = 100 - percent;
        let (factor, divisor) = match role {
            PriceRole::Before => (remaining, 100),
            PriceRole::After => (100, remaining),
        };
        Self::Recovered {
            calculated: reading.amount.share(factor, divisor),
            savings: reading.amount.share(percent, divisor),
            reading,
            role,
            percent,
        }
    }
}

struct Badge {
    left: usize,
    right: usize,
    rows: Range<usize>,
}

struct Strike {
    left: usize,
    right: usize,
    background: u8,
    // Centre of the diagonal stroke at the left edge.
    y: f32,
}

struct Layout {
    strike: Strike,
    original_rows: Range<usize>,
    sale: Candidate,
    adjusted: Option<Frame>,
    badge: Option<Badge>,
}

impl Layout {
    fn stacked(&self) -> bool {
        self.original_rows.end <= self.sale.first
    }

    fn original_clipped(&self, width: usize) -> bool {
        self.strike.left < 4 || width - self.strike.right < 4
    }

    fn on_original(&self, (x, y): (usize, usize)) -> bool {
        if self.stacked() {
            y < self.sale.first
        } else {
            x < self.strike.right
        }
    }
}

impl Frame {
    pub fn offer(&self) -> Option<Offer> {
        OcrSession::default().offer(self)
    }

    pub(crate) fn offer_with(&self, session: &OcrSession) -> Option<Offer> {
        if let Some(layout) = self.discount_layout()
            && !layout.original_clipped(self.width)
        {
            let on_original = layout.on_original(self.pointer);
            let source = layout.adjusted.as_ref().unwrap_or(self);
            let before =
                source.original(&layout.strike, layout.original_rows, on_original, session);
            // Only a complete single price can be the other half. Splitting
            // adjacent prices by pointer would make the two hovers disagree.
            let badge = layout.badge;
            let sale = layout.sale;
            let after = self.read_candidate(sale.clone(), None, session);
            return match (before, after) {
                (Some(before), Some(after)) => Some(match before.amount.savings(&after.amount) {
                    Some(savings) => Offer::Discount {
                        before,
                        after,
                        savings,
                    },
                    None => Offer::Single(if on_original { before } else { after }),
                }),
                (Some(before), None)
                    if on_original
                        && !sale.clipped
                        && badge.is_some()
                        // A failed whole-line read can hide two adjacent prices.
                        && self.read_candidate(sale.clone(), Some(sale.left), session).is_none() =>
                {
                    Some(source.recover(before, PriceRole::Before, badge, session))
                }
                (None, Some(after)) if !on_original => {
                    Some(source.recover(after, PriceRole::After, badge, session))
                }
                (before, _) if on_original => before.map(Offer::Single),
                _ => self.reading_with(session).map(Offer::Single),
            };
        }
        self.reading_with(session).map(Offer::Single)
    }

    pub(super) fn watched_candidate(&self) -> Option<Candidate> {
        if let Some(mut layout) = self.discount_layout() {
            let clipped = layout.original_clipped(self.width);
            let stacked = layout.stacked();
            let sale = &mut layout.sale;
            sale.clipped |= clipped;
            sale.left = sale.left.min(layout.strike.left);
            if stacked {
                sale.right = sale.right.max(layout.strike.right);
                sale.height += sale.first - layout.original_rows.start;
                sale.first = layout.original_rows.start;
                return Some(layout.sale);
            }
            if let Some(badge) = layout.badge {
                sale.left = badge.left;
                // price_region adds one row below the group. Include the
                // bottom margin used to validate the badge as well.
                sale.height = badge.rows.end - 1 - sale.first;
            }
            let extra = 3.min(sale.first - 1);
            sale.first -= extra;
            sale.height += extra;
            return Some(layout.sale);
        }
        self.candidate()
    }

    // Steam's badge has a solid mid-tone field, dark lettering and
    // matching padding above and below the neighbouring price.
    fn badge(&self, price_left: usize, sale: &Candidate) -> Option<Badge> {
        let h = sale.height;
        let top = sale.first.checked_sub(2)?;
        let bottom = sale.first + h + 1;
        if bottom >= self.pixels.len() / self.width {
            return None;
        }
        let pixel = |x: usize, y: usize| self.pixels[y * self.width + x];
        let right = (0..price_left)
            .rev()
            .find(|&x| (top..=bottom).any(|y| pixel(x, y) >= 64))?
            + 1;
        if price_left - right > h {
            return None;
        }
        let field = pixel(right - 1, top);
        if !(128..=200).contains(&field)
            || !(top..=bottom).all(|y| pixel(right - 1, y).abs_diff(field) < 10)
        {
            return None;
        }
        let left = (0..right)
            .rev()
            .find(|&x| {
                [top, bottom]
                    .iter()
                    .any(|&y| pixel(x, y).abs_diff(field) >= 10)
            })
            .map_or(0, |x| x + 1);
        (2 * h..=6 * h).contains(&(right - left)).then_some(Badge {
            left,
            right,
            rows: top..bottom + 1,
        })
    }

    fn recover(
        &self,
        reading: Reading,
        role: PriceRole,
        badge: Option<Badge>,
        session: &OcrSession,
    ) -> Offer {
        if let Some(badge) = badge
            && let Some(percent) = self.percent(badge, session)
        {
            return Offer::from_percent(reading, role, percent);
        }
        Offer::Single(reading)
    }

    fn percent(&self, Badge { left, right, rows }: Badge, session: &OcrSession) -> Option<u8> {
        let width = right - left;
        let height = rows.len();
        let field = self.pixels[rows.start * self.width + left];
        let pixels: Vec<_> = rows
            .flat_map(|y| &self.pixels[y * self.width + left..y * self.width + right])
            .map(|&v| (u16::from(field.saturating_sub(v)) * 255 / u16::from(field)) as u8)
            .collect();
        let crop = crate::Crop {
            session,
            pixels: &pixels,
            width,
            preview: false,
            discount: false,
        };
        let text = crop.read(0, width, 0, height, crate::ocr::Mode::Number)?;
        if text.confidence < 70 {
            return None;
        }
        text.value
            .strip_prefix(['-', '−'])?
            .strip_suffix('%')?
            .parse()
            .ok()
    }

    fn discount_layout(&self) -> Option<Layout> {
        let (px, py) = self.pointer;
        let h = self.pixels.len().checked_div(self.width)?;
        if px >= self.width || py >= h || !self.pixels.len().is_multiple_of(self.width) {
            return None;
        }
        // A solid badge to the left can also cover a diagonal. Look for
        // the crossed-out row above the price before testing that field.
        self.stacked_layout().or_else(|| self.horizontal_layout())
    }

    fn horizontal_layout(&self) -> Option<Layout> {
        let (px, py) = self.pointer;
        let h = self.height();
        let bright = |x: usize| {
            (py.saturating_sub(5)..(py + 6).min(h)).any(|y| self.pixels[y * self.width + x] > 210)
        };
        let x = if (px.saturating_sub(4)..(px + 5).min(self.width)).any(bright) {
            px
        } else {
            (px..self.width).find(|&x| bright(x))?
        };
        // The high end of a strike can extend above the bright price.
        let sale = self
            .candidate_at((x, py))
            .or_else(|| (x > px && py + 3 < h).then(|| self.candidate_at((x, py + 3)))?)?;
        if sale.first == 0 || sale.first + sale.height >= h {
            return None;
        }
        // The expanded preview casts the same shadow on both prices. Use
        // the bright price to measure it before looking for the dim stroke.
        let adjusted = self
            .level_preview(sale.left, sale.right, sale.first, sale.height, 0)
            .map(|pixels| Frame {
                pixels,
                width: self.width,
                pointer: self.pointer,
            });
        let source = adjusted.as_ref().unwrap_or(self);
        let strike = source.strike(&sale)?;
        Some(Layout {
            badge: source.badge(strike.left, &sale),
            strike,
            original_rows: sale.first..sale.first + sale.height,
            sale,
            adjusted,
        })
    }

    // At a capture boundary the missing end of the diagonal cannot be
    // fitted yet. Check for the other row before accepting a single price.
    pub(super) fn stacked_edge(&self, group: &Candidate) -> bool {
        let height = self.height();
        let near = 2 * group.height;
        let row =
            |y: usize| &self.pixels[y * self.width + group.left..y * self.width + group.right];
        let end = group.first + group.height;
        let bright = (group.first..end).any(|y| row(y).iter().any(|&v| v > 210));
        let (edge, gap, ink) = if bright {
            (0, 0..group.first, 64..=174)
        } else {
            (height - 1, end..height, 211..=255)
        };
        gap.len() <= near
            && row(edge).iter().filter(|v| ink.contains(*v)).count() >= 3
            && gap.into_iter().any(|y| row(y).iter().all(|&v| v < 64))
    }

    fn stacked_layout(&self) -> Option<Layout> {
        let (px, py) = self.pointer;
        // Start on either row. The next bright line must have its own
        // crossed-out price immediately above it, aligned at the right.
        // A shorter sale can start several digits to the right of the
        // pointer. Prefer the local columns to nearby buttons and labels.
        let below = py.saturating_sub(2)..self.height().min(py + 48);
        let bright = |columns: Range<usize>| {
            below.clone().find_map(|y| {
                columns
                    .clone()
                    .find(|&x| self.pixels[y * self.width + x] > 210)
                    .map(|x| (x, y))
            })
        };
        let local = px.saturating_sub(6)..(px + 7).min(self.width);
        let right = px + 7..(px + 48).min(self.width);
        [local, right]
            .into_iter()
            .find_map(|columns| self.stacked_pair(self.candidate_at(bright(columns)?)?))
    }

    fn stacked_pair(&self, sale: Candidate) -> Option<Layout> {
        let (px, py) = self.pointer;
        let h = sale.height;
        if h < 6 || sale.first < 2 || sale.first + h >= self.height() {
            return None;
        }
        let above = sale.first.saturating_sub(h + h / 2)..sale.first;
        let peak = |x| {
            above
                .clone()
                .map(|y| self.pixels[y * self.width + x])
                .max()
                .unwrap()
        };
        let dim = |x| (64..175).contains(&peak(x));
        let anchor = (sale.right.saturating_sub(h / 3)..sale.right)
            .rev()
            .find(|&x| dim(x))?;
        let right = (anchor..self.width).find(|&x| !dim(x))?;
        let left = (0..anchor).rev().find(|&x| !dim(x))? + 1;
        if right.abs_diff(sale.right) > h / 3
            || right - left < 2 * h
            || peak(left - 1) >= 64
            || peak(right) >= 64
        {
            return None;
        }
        let mut rows =
            above.filter(|&y| (left..right).any(|x| self.pixels[y * self.width + x] >= 64));
        let first = rows.next()?;
        let end = rows.next_back()? + 1;
        let on_original = (left..right).contains(&px) && (first..end).contains(&py);
        let on_sale =
            (sale.left..sale.right).contains(&px) && (sale.first..sale.first + h).contains(&py);
        if first == 0
            || end >= sale.first
            || sale.first - end > h / 2
            || end - first < h / 2
            || end - first > h + 2
            || !(on_original || on_sale)
        {
            return None;
        }
        let original_rows = first..end;
        let background = self.pixels[first * self.width + left - 1];
        let strike = self.fit_strike(left, right, original_rows.clone(), background)?;
        Some(Layout {
            strike,
            original_rows,
            sale,
            adjusted: None,
            // Stacked badges may contain an additional bundle percentage.
            // Only compare two complete prices, never infer a missing one.
            badge: None,
        })
    }

    fn strike(&self, sale: &Candidate) -> Option<Strike> {
        let (px, py) = self.pointer;
        let peak = |x, rows: Range<usize>| {
            rows.map(|y| self.pixels[y * self.width + x])
                .max()
                .unwrap_or(0)
        };
        let rows = sale.first..sale.first + sale.height;
        let expanded = rows.start.saturating_sub(3)..rows.end;
        let gap = (0..sale.left)
            .rev()
            .find(|&x| peak(x, expanded.clone()) < 64)?;
        let right = (0..gap).rev().find(|&x| peak(x, expanded.clone()) >= 64)? + 1;
        if sale.left - right > sale.height * 2 / 3
            || (px >= right && px < sale.left)
            || px >= sale.right
            || py < expanded.start.max(1)
            || py >= rows.end
            || (px >= sale.left && py < sale.first)
        {
            return None;
        }
        let left = (0..right)
            .rev()
            .find(|&x| !(64..175).contains(&peak(x, expanded.clone())))?
            + 1;
        if left > px || right - left < 2 * sale.height {
            return None;
        }
        self.fit_strike(left, right, rows, 0)
    }

    fn fit_strike(
        &self,
        left: usize,
        right: usize,
        rows: Range<usize>,
        background: u8,
    ) -> Option<Strike> {
        let h = self.height();
        // Steam draws an upward strike at roughly eight degrees. Require
        // continuous ink along it, including across all inter-digit spaces.
        let mut best = None;
        // The lighter background in search results leaves visible fragments
        // between digits unless the antialiased line is fitted more finely.
        let bg = f32::from(background);
        let scale = if background > 16 { 32 } else { 16 };
        for i in rows.start * scale..rows.end * scale {
            let s = Strike {
                left,
                right,
                background,
                y: i as f32 / scale as f32,
            };
            let mut score = 0;
            for x in left..right {
                let y = s.row(x).round() as usize;
                if y == 0 || y + 1 >= h {
                    score = 0;
                    break;
                }
                let v = self.pixels[y * self.width + x];
                // Antialiasing can extend the currency bar one column past the line.
                if v < 45 && x > left && x + 1 < right {
                    score = 0;
                    break;
                }
                for j in [y - 1, y, y + 1] {
                    let expected = ((f32::from(INK) - bg)
                        * (1.0 - (s.row(x) - j as f32).abs()).max(0.0)
                        + bg) as u8;
                    score += usize::from(expected.min(self.pixels[j * self.width + x]));
                }
            }
            if score > 0 && best.as_ref().is_none_or(|(v, _)| score > *v) {
                best = Some((score, s));
            }
        }
        Some(best?.1)
    }

    fn original(
        &self,
        strike: &Strike,
        rows: Range<usize>,
        on_original: bool,
        session: &OcrSession,
    ) -> Option<Reading> {
        let width = strike.right - strike.left + 16;
        let mut pixels = vec![0; width * (rows.len() + 8)];
        let mut first = rows.len();
        let mut last = 0;
        for x in strike.left..strike.right {
            let mid = strike.row(x);
            for (dy, y) in rows.clone().enumerate() {
                let mut v = self.pixels[y * self.width + x];
                if (y as f32 - mid).abs() < 1.0 {
                    let above = y - 1;
                    let below = y + 1;
                    let alpha = 1.0 - (y as f32 - mid).abs();
                    // Undo alpha blending. At full coverage only neighbouring
                    // vertical strokes and the top bar of ₸ can be recovered.
                    v = if alpha > 0.9 {
                        let vertical = self.pixels[above * self.width + x]
                            .min(*self.pixels.get(below * self.width + x)?);
                        let horizontal = self.pixels[y * self.width + x - 2]
                            .min(*self.pixels.get(y * self.width + x + 2)?);
                        vertical
                            .saturating_sub(25)
                            .max(if horizontal >= 120 && dy <= 2 {
                                horizontal
                            } else {
                                0
                            })
                    } else {
                        ((v as f32 - f32::from(INK) * alpha) / (1.0 - alpha))
                            .clamp(0.0, f32::from(INK)) as u8
                    };
                }
                let v = (u16::from(v) * 255 / u16::from(INK)).min(255) as u8;
                if v >= 128 {
                    first = first.min(dy);
                    last = last.max(dy);
                }
                pixels[(dy + 4) * width + x - strike.left + 8] = v;
            }
        }
        if on_original
            && !(rows.start + first..=rows.start + last).contains(&self.pointer.1)
            && (strike.row(self.pointer.0) - self.pointer.1 as f32).abs() > 1.0
        {
            return None;
        }
        // Lift thin strokes on the smallest card digits.
        let read = |pixels| {
            let frame = Frame {
                pixels,
                width,
                pointer: (width / 2, 4 + (first + last) / 2),
            };
            frame.read_candidate(frame.candidate()?, None, session)
        };
        let height = last.checked_sub(first)? + 1;
        if height <= 11 {
            // The compact list needs less correction than the smaller cards.
            // Keep the unmodified bars if brightening joined the currency to a digit.
            let gamma = if strike.background > 16 {
                0.9
            } else if height == 11 {
                0.75
            } else {
                0.6
            };
            let enhanced = pixels
                .iter()
                .map(|&v| ((v as f32 / 255.0).powf(gamma) * 255.0) as u8)
                .collect();
            if let Some(price) = read(enhanced) {
                return Some(price);
            }
        }
        read(pixels)
    }
}

impl Strike {
    fn row(&self, x: usize) -> f32 {
        self.y - (x - self.left) as f32 * 0.14
    }
}
