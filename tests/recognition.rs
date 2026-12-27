use pricelens::{Amount, Currency, Frame};

#[path = "recognition/profile.rs"]
mod profile;

#[path = "recognition/metrics.rs"]
mod metrics;
use metrics::price;

#[test]
fn idle_session_releases_ocr_and_reads_a_fresh_offer() {
    let mut session = pricelens::OcrSession::default();
    assert!(session.deadline().is_none());
    let frame = price((32, 15));
    assert!(session.offer(&frame).is_some());
    let deadline = session.deadline().unwrap();
    assert!(!session.expire(deadline - std::time::Duration::from_millis(1)));
    assert!(session.expire(deadline));
    assert!(session.deadline().is_none());
    let Some(pricelens::Offer::Single(reading)) = session.offer(&synthetic("5,99 USD", 18, 12))
    else {
        panic!("expected a fresh offer after reloading OCR");
    };
    assert_eq!(
        reading.amount,
        Amount {
            minor: 599,
            currency: Currency::USD
        }
    );
    assert!(session.deadline().is_some());
}

#[test]
fn only_an_ocr_request_extends_the_five_minute_deadline() {
    use std::time::{Duration, Instant};
    let mut session = pricelens::OcrSession::default();
    let start = Instant::now();
    session.offer(&price((32, 15))).unwrap();
    let first = session.deadline().unwrap();
    assert!(first >= start + Duration::from_secs(300));
    assert!(first <= Instant::now() + Duration::from_secs(300));
    assert!(session.offer(&price((0, 0))).is_none());
    assert_eq!(session.deadline(), Some(first));
    session.offer(&price((60, 15))).unwrap();
    assert!(!session.expire(first));
    session.unload();
    assert!(session.deadline().is_none());
}

#[test]
fn reads_source_amount_in_tenge_under_pointer() {
    assert_eq!(
        price((32, 15)).recognize(),
        Some(Amount {
            minor: 268000,
            currency: Currency::KZT
        })
    );
}

#[test]
fn price_region_tracks_the_whole_amount_without_nearby_animation() {
    let mut frame = price((60, 15));
    let original = frame.price_region().unwrap();
    frame.pixels[1500] = 255;
    frame.pixels[32] = 100;
    let mut frame = frame
        .with_context(|| panic!("isolated pixel at the edge"))
        .unwrap();
    assert_eq!(frame.price_region().unwrap().pixels, original.pixels);
    // The pointer is over ₸, but the leftmost digit has changed.
    for row in frame.pixels.chunks_exact_mut(frame.width) {
        row[12..20].fill(34);
    }
    assert_ne!(frame.price_region().unwrap().pixels, original.pixels);
}

#[test]
fn price_region_detects_a_new_thousands_digit_across_a_wide_space() {
    let mut before = price((60, 15));
    let mut after = price((60, 15));
    for (old, new) in before
        .pixels
        .chunks_exact_mut(100)
        .zip(after.pixels.chunks_exact_mut(100))
    {
        old[12..20].fill(34);
        new.copy_within(12..20, 10);
        new[18..20].fill(34);
    }
    // A taller label elsewhere on the same line changes the tolerated gap.
    for y in 8..=22 {
        before.pixels[y * 100 + 95] = 255;
        after.pixels[y * 100 + 95] = 255;
    }
    assert_eq!(before.recognize().unwrap().minor, 68_000);
    assert_eq!(after.recognize().unwrap().minor, 268_000);
    let watched = before.price_region().unwrap();
    let x = before.pointer.0 - watched.pointer.0;
    let y = before.pointer.1 - watched.pointer.1;
    let changed = watched
        .pixels
        .chunks_exact(watched.width)
        .zip(after.pixels.chunks_exact(after.width).skip(y))
        .any(|(old, new)| old != &new[x..x + watched.width]);
    assert!(changed);
}

#[test]
fn ignores_pointer_outside_source_amount() {
    for point in [(11, 15), (66, 15), (32, 8), (32, 22)] {
        assert_eq!(price(point).recognize(), None);
    }
}

#[test]
fn letter_t_is_not_tenge() {
    let mut frame = price((32, 15));
    frame.pixels[956..966].fill(34);
    assert_eq!(frame.recognize(), None);
}

#[test]
fn compact_bold_tenge_has_two_thick_bars() {
    let mut frame = price((60, 15));
    for row in [10, 13] {
        frame.pixels.copy_within(956..966, row * frame.width + 56);
    }
    assert_eq!(
        frame.recognize(),
        Some(Amount {
            minor: 268000,
            currency: Currency::KZT
        })
    );
}

#[path = "../src/render.rs"]
mod render;

fn synthetic(text: &str, size: i32, x: usize) -> Frame {
    let (pixels, width) = render::render(text, size).unwrap();
    Frame {
        pixels,
        width,
        pointer: (x, (size * 4 / 5) as usize),
    }
}

fn assert_amount_at(frame: &mut Frame, point: (usize, usize), expected: &str) {
    frame.pointer = point;
    assert_eq!(
        frame.recognize().map(|a| a.to_string()).as_deref(),
        Some(expected),
        "at {point:?}"
    );
}

// Draw independent columns and rows into a single desktop crop.
fn steam_view(labels: &[(usize, usize, &str, i32)]) -> Frame {
    let mut frame = Frame {
        width: 400,
        pixels: vec![0; 400 * 73],
        pointer: (0, 0),
    };
    for &(x, y, text, size) in labels {
        let (pixels, width) = render::render(text, size).unwrap();
        for (row, line) in pixels.chunks_exact(width).enumerate() {
            let start = (y + row) * frame.width + x;
            for (dst, src) in frame.pixels[start..start + width].iter_mut().zip(line) {
                *dst = (*dst).max(*src);
            }
        }
    }
    frame
}

#[test]
fn inventory_reads_starting_price_but_not_its_caption() {
    let mut frame = steam_view(&[(30, 8, "от 510 ₽", 18), (30, 32, "123", 16)]);
    // Dim the caption independently from the price.
    for row in frame.pixels.chunks_exact_mut(frame.width) {
        for pixel in &mut row[30..55] {
            *pixel = (*pixel as u16 * 9 / 10) as u8;
        }
    }
    assert_amount_at(&mut frame, (70, 22), "510 RUB");
    frame.pointer = (40, 22);
    assert_eq!(frame.recognize(), None);
}

#[test]
fn cart_distinguishes_item_and_total() {
    let mut frame = steam_view(&[(180, 0, "510 ₽", 18), (120, 22, "Итого: 800 ₽", 22)]);
    assert_amount_at(&mut frame, (195, 14), "510 RUB");
    assert_amount_at(&mut frame, (210, 40), "800 RUB");
}

#[test]
fn wallet_separates_balance_from_top_up_amount() {
    let mut frame = steam_view(&[(10, 0, "Баланс: 2 680 ₸", 20), (100, 26, "500 ₸", 18)]);
    assert_amount_at(&mut frame, (130, 16), "2680 KZT");
    assert_amount_at(&mut frame, (112, 40), "500 KZT");
}

#[test]
fn wishlist_selects_price_in_the_row_with_a_discount_badge() {
    let mut frame = steam_view(&[
        (90, 0, "−50 %", 18),
        (200, 0, "$5.99", 18),
        (200, 30, "$9.99", 18),
    ]);
    assert_amount_at(&mut frame, (215, 14), "5.99 USD");
    assert_amount_at(&mut frame, (215, 44), "9.99 USD");
    frame.pointer = (111, 14);
    assert_eq!(frame.recognize(), None);
}

#[test]
fn inventory_keeps_adjacent_prices_separate_after_a_caption() {
    let mut frame = synthetic("от 510 ₽ US$5.99", 18, 38);
    for (x, expected) in [(38, "510 RUB"), (102, "5.99 USD")] {
        assert_amount_at(&mut frame, (x, 14), expected);
    }
}

#[test]
fn market_reads_starting_price_with_a_wider_caption() {
    let mut frame = synthetic("От 15,00 KZT", 18, 45);
    for line in frame.pixels.chunks_exact_mut(frame.width) {
        line.copy_within(16..line.len() - 2, 18);
    }
    assert_amount_at(&mut frame, (45, 14), "15 KZT");
    frame.pointer.0 = 12;
    assert_eq!(frame.recognize(), None);
}

#[test]
fn inventory_distinguishes_starting_price_from_sales_count() {
    let mut frame = steam_view(&[
        (10, 0, "Начальная цена: 55₸", 16),
        (10, 22, "Продано за 24 часа: 273", 16),
    ]);
    assert_amount_at(&mut frame, (145, 13), "55 KZT");
    frame.pointer = (172, 35);
    assert_eq!(frame.recognize(), None);
}

#[test]
fn wallet_balance_has_three_pixel_tenge_bars() {
    let mut frame = synthetic("510,25", 30, 18);
    let top = frame.pixels.iter().position(|&p| p >= 128).unwrap() / frame.width;
    let x = frame
        .pixels
        .chunks_exact(frame.width)
        .filter_map(|row| row.iter().rposition(|&p| p >= 128))
        .max()
        .unwrap()
        + 4;
    for y in 0..22 {
        let start = (top + y) * frame.width + x;
        match y {
            0..=2 | 5..=7 => frame.pixels[start..start + 17].fill(255),
            8.. => frame.pixels[start + 7..start + 10].fill(255),
            _ => {}
        }
    }
    assert_amount_at(&mut frame, (x + 8, top + 10), "510.25 KZT");
}

#[test]
fn market_selects_the_hovered_lot_beside_quantity() {
    let mut frame = steam_view(&[
        (30, 0, "120", 16),
        (200, 0, "$0.03", 16),
        (30, 19, "45", 16),
        (200, 19, "$0.05", 16),
        (30, 38, "8", 16),
        (200, 38, "$0.10", 16),
    ]);
    for (y, expected) in [(13, "0.03 USD"), (32, "0.05 USD"), (51, "0.10 USD")] {
        assert_amount_at(&mut frame, (215, y), expected);
    }
    frame.pointer = (40, 32);
    assert_eq!(frame.recognize(), None);
}

#[test]
fn reads_dollars_with_decimal_comma() {
    assert_eq!(
        synthetic("5,99 USD", 18, 12)
            .recognize()
            .map(|a| a.to_string()),
        Some("5.99 USD".into())
    );
}

#[test]
fn steam_formats() {
    let mut failures = vec![];
    for size in [14, 16, 18, 20, 23, 24, 27, 28, 32, 36] {
        for (labels, number, expected) in [
            ("₸ KZT тг тг. тенге", "14 999,50", "14999.50 KZT"),
            ("₽ RUB руб руб.", "510", "510 RUB"),
            ("$ USD US$", "5.99", "5.99 USD"),
        ] {
            for label in labels.split_whitespace() {
                for text in [
                    format!("{label}{number}"),
                    format!("{number} {label}"),
                    format!("{label} {number}"),
                    format!("{number}{label}"),
                ] {
                    let result = synthetic(&text, size, 12)
                        .recognize()
                        .map(|a| a.to_string());
                    if result.as_deref() != Some(expected) {
                        failures.push(format!("{size} {text} {result:?}"));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn known_foreign_suffix_does_not_load_ocr_or_extend_its_lifetime() {
    let mut session = pricelens::OcrSession::default();
    let foreign = synthetic("5 HK$", 18, 12);
    assert_eq!(session.offer(&foreign), None);
    assert!(session.deadline().is_none());
    session.offer(&price((32, 15))).unwrap();
    let deadline = session.deadline();
    assert_eq!(session.offer(&foreign), None);
    assert_eq!(session.deadline(), deadline);
}

#[test]
fn ignores_non_prices_and_unsupported_currencies() {
    for size in [18, 27, 36] {
        for text in [
            "14999",
            "−75 %",
            "25.12.2026",
            "510 Р",
            "510 P",
            "510 Т",
            "Т510",
            "Р510",
            "P510",
            "CDN$5",
            "A$5",
            "HK$5",
            "5 CDN$",
            "5 A$",
            "5 HK$",
            "510 €",
        ] {
            assert_eq!(
                synthetic(text, size, 12).recognize(),
                None,
                "{text} at {size}"
            );
        }
    }
}

#[test]
fn chooses_only_the_amount_under_the_pointer() {
    let mut frame = synthetic("510 ₽       US$5.99", 18, 16);
    for (x, expected) in [(16, Some("510 RUB")), (65, None), (100, Some("5.99 USD"))] {
        frame.pointer.0 = x;
        assert_eq!(
            frame.recognize().map(|a| a.to_string()).as_deref(),
            expected,
            "x={x}"
        );
    }
}

#[test]
fn reads_ungrouped_tenge_at_the_end_of_the_price() {
    for size in [18, 23, 27, 32, 36] {
        let mut frame = synthetic("14999 KZT", size, 12);
        frame.pointer.0 = frame
            .pixels
            .iter()
            .enumerate()
            .filter(|&(_, &v)| v >= 128)
            .map(|(i, _)| i % frame.width)
            .max()
            .unwrap();
        assert_eq!(
            frame.recognize(),
            Some(Amount {
                minor: 1499900,
                currency: Currency::KZT
            }),
            "size {size}"
        );
    }
}

#[test]
fn adjacent_prices_with_a_single_space() {
    let mut frame = synthetic("510 ₽ US$5.99", 18, 16);
    for (x, expected) in [(16, "510 RUB"), (80, "5.99 USD")] {
        frame.pointer.0 = x;
        assert_eq!(
            frame.recognize().map(|a| a.to_string()).as_deref(),
            Some(expected),
            "x={x}"
        );
    }
}

#[test]
fn distinguishes_grouping_from_decimal_separators() {
    for (text, expected) in [
        ("14,999.50 USD", 1499950),
        ("14.999,50 USD", 1499950),
        ("14,999 USD", 1499900),
        ("14.999 USD", 1499900),
    ] {
        assert_eq!(
            synthetic(text, 18, 16).recognize(),
            Some(Amount {
                minor: expected,
                currency: Currency::USD
            }),
            "{text}"
        );
    }
}

#[test]
fn store_price_at_each_quarter_step_from_100_to_200_percent() {
    for quarters in 4..=8 {
        check_store_price(quarters);
    }
}

fn check_store_price(quarters: usize) {
    // Bilinear sampling at 4/quarters of each destination coordinate.
    let original = price((32, 15));
    let mut scaled = Frame {
        width: 25 * quarters,
        pointer: (8 * quarters, (15 * quarters + 2) / 4),
        pixels: vec![],
    };
    for y in 0..8 * quarters {
        for x in 0..scaled.width {
            let mut value = 0;
            let (fx, fy) = (x * 4 % quarters, y * 4 % quarters);
            for (dx, wx) in [quarters - fx, fx].into_iter().enumerate() {
                for (dy, wy) in [quarters - fy, fy].into_iter().enumerate() {
                    let row = (y * 4 / quarters + dy).min(31);
                    let col = (x * 4 / quarters + dx).min(99);
                    value += wx * wy * original.pixels[row * 100 + col] as usize;
                }
            }
            scaled.pixels.push((value / (quarters * quarters)) as u8);
        }
    }
    assert_eq!(
        scaled.recognize(),
        Some(Amount {
            minor: 268000,
            currency: Currency::KZT
        }),
        "scale {}%",
        quarters * 25
    );
}

#[test]
fn store_price_next_to_artwork() {
    let mut frame = price((32, 15));
    for row in frame.pixels.chunks_mut(100) {
        row[85..].fill(200);
    }
    assert_eq!(
        frame.recognize(),
        Some(Amount {
            minor: 268000,
            currency: Currency::KZT
        })
    );
}

#[test]
fn sale_price_is_separate_from_dim_previous_price() {
    let mut frame = price((32, 15));
    for (y, row) in frame.pixels.chunks_mut(100).enumerate() {
        row[85..].fill(200);
        if (9..22).contains(&y) {
            row[1..9].fill(145);
        }
    }
    assert_eq!(
        frame.recognize(),
        Some(Amount {
            minor: 268000,
            currency: Currency::KZT
        })
    );
}

fn cropped_dollars() -> Frame {
    let mut frame = synthetic("$5", 24, 23);
    let left = frame
        .pixels
        .iter()
        .enumerate()
        .filter(|&(_, &v)| v >= 128)
        .map(|(i, _)| i % frame.width)
        .min()
        .unwrap();
    frame.pixels = frame
        .pixels
        .chunks(frame.width)
        .flat_map(|row| row[left..].iter().copied())
        .collect();
    frame.pointer.0 -= left;
    frame.width -= left;
    frame
}

#[test]
fn dollar_at_the_edge_is_not_enough_to_establish_usd() {
    assert_eq!(cropped_dollars().recognize(), None);
}

#[test]
fn expands_once_to_distinguish_us_dollars_from_other_dollars() {
    for (text, x, expected) in [("CDN$5", 72, None), ("US$5", 52, Some("5 USD"))] {
        let frame = cropped_dollars()
            .with_context(|| Some(synthetic(text, 24, x)))
            .unwrap();
        assert_eq!(
            frame.recognize().map(|a| a.to_string()).as_deref(),
            expected,
            "{text}"
        );
    }
    assert_eq!(
        cropped_dollars()
            .with_context(|| Some(cropped_dollars()))
            .and_then(|f| f.recognize()),
        None
    );
}

#[test]
fn warns_about_a_faint_digit_without_losing_the_source_amount() {
    let mut frame = price((32, 15));
    assert_eq!(frame.reading().unwrap().warning, None);
    for row in frame.pixels.chunks_mut(100) {
        for pixel in &mut row[37..46] {
            *pixel = (*pixel).min(155);
        }
    }
    let result = frame.reading().unwrap();
    assert_eq!(result.amount.to_string(), "2680 KZT");
    assert_eq!(result.warning, Some(pricelens::Warning::FaintDigit));
    assert!(result.to_string().contains("2680 KZT"));
    assert!(result.to_string().contains("Проверьте"));
}

#[test]
fn rejects_other_dollar_prefixes_on_either_side_of_the_amount() {
    let mut failures = vec![];
    for label in [
        "A$", "CDN$", "HK$", "S$", "R$", "NZ$", "CA$", "C$", "NT$", "AU$", "B$", "SG$", "MX$",
        "Z$", "ARS$", "CLP$", "COL$",
    ] {
        for text in [
            format!("{label}5"),
            format!("5 {label}"),
            format!("5{label}"),
        ] {
            if let Some(result) = synthetic(&text, 18, 12).reading() {
                failures.push(format!("{text} -> {result}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn keeps_a_faint_leading_digit_next_to_artwork() {
    let mut frame = price((32, 15));
    for row in frame.pixels.chunks_mut(100) {
        row[85..].fill(200);
        for pixel in &mut row[12..21] {
            *pixel = (*pixel).min(155);
        }
    }
    let result = frame.reading().unwrap();
    assert_eq!(result.amount.to_string(), "2680 KZT");
    assert_eq!(result.warning, Some(pricelens::Warning::FaintDigit));
}

#[test]
fn faint_foreign_prefix_next_to_artwork_is_still_part_of_the_label() {
    let mut frame = synthetic("CDN$5", 24, 72);
    for row in frame.pixels.chunks_mut(frame.width) {
        row[110..].fill(200);
        for pixel in &mut row[..54] {
            *pixel = (*pixel).min(155);
        }
    }
    assert_eq!(frame.reading(), None);
}

fn store_frame(data: &str, pointer: (usize, usize)) -> Frame {
    let width = data.lines().next().unwrap().len() / 2;
    let pixels = data
        .lines()
        .flat_map(|line| {
            (0..width).map(move |x| u8::from_str_radix(&line[x * 2..x * 2 + 2], 16).unwrap())
        })
        .collect();
    Frame {
        width,
        pixels,
        pointer,
    }
}

#[test]
fn compact_preview_keeps_dim_top_bar_and_digits() {
    let mut frame = synthetic("1 089", 16, 12);
    let split = 16;
    for row in frame.pixels.chunks_exact_mut(frame.width) {
        row.copy_within(split.., split - 1);
    }
    let top = frame.pixels.iter().position(|&p| p >= 128).unwrap() / frame.width;
    let x = frame
        .pixels
        .chunks_exact(frame.width)
        .filter_map(|row| row.iter().rposition(|&p| p >= 128))
        .max()
        .unwrap()
        + 3;
    for (dy, peak) in [106, 120, 137, 151, 169, 182, 184, 201, 210, 218, 231]
        .into_iter()
        .enumerate()
    {
        let start = (top + dy) * frame.width;
        let row = &mut frame.pixels[start..start + frame.width];
        match dy {
            0 | 2 => row[x..x + 7].fill(255),
            3.. => row[x + 3..x + 5].fill(255),
            _ => {}
        }
        for p in row {
            *p = (*p as u16 * peak / 255) as u8;
        }
    }
    assert_amount_at(&mut frame, (x + 3, top + 6), "1089 KZT");
}

#[test]
fn expanded_store_preview_keeps_the_sale_price() {
    let mut frame = store_frame(include_str!("preview-3832.txt"), (150, 12));
    for x in [125, 150, 174] {
        assert_amount_at(&mut frame, (x, 12), "3832 KZT");
    }
}

#[test]
fn edition_price_with_a_thousands_space() {
    for x in [9, 42, 72] {
        let frame = store_frame(include_str!("edition.txt"), (x, 10));
        assert_eq!(
            frame.recognize(),
            Some(Amount {
                minor: 2399900,
                currency: Currency::KZT
            })
        );
    }
}

#[test]
fn sale_price_with_a_thousands_space() {
    let frame = store_frame(include_str!("sale.txt"), (34, 9));
    assert_eq!(
        frame.recognize(),
        Some(Amount {
            minor: 1169900,
            currency: Currency::KZT
        })
    );
}

#[test]
fn a_clipped_original_requests_more_context_from_the_sale_price() {
    let full = store_frame(include_str!("card-11699.txt"), (150, 12));
    let clipped = Frame {
        pointer: (90, 12),
        width: full.width - 60,
        pixels: full
            .pixels
            .chunks_exact(full.width)
            .flat_map(|row| row[60..].iter().copied())
            .collect(),
    };
    let frame = clipped.with_context(|| Some(full)).unwrap();
    assert!(matches!(
        frame.offer(),
        Some(pricelens::Offer::Discount { .. })
    ));
}

#[test]
fn two_close_sale_candidates_do_not_share_the_crossed_out_price() {
    let card = store_frame(include_str!("card-11699.txt"), (70, 12));
    let other = store_frame(include_str!("card-190.txt"), (130, 12));
    let mut frame = Frame {
        width: 250,
        pixels: vec![0; 250 * 25],
        pointer: (70, 12),
    };
    for ((row, a), b) in frame
        .pixels
        .chunks_exact_mut(250)
        .zip(card.pixels.chunks_exact(card.width))
        .zip(other.pixels.chunks_exact(other.width))
    {
        row[..card.width].copy_from_slice(a);
        row[191..236].copy_from_slice(&b[115..160]);
    }
    for (x, expected) in [(70, "17999 KZT"), (150, "11699 KZT"), (205, "190 KZT")] {
        frame.pointer.0 = x;
        let result = frame.offer();
        let Some(pricelens::Offer::Single(price)) = result else {
            panic!("{x} {result:?}")
        };
        assert_eq!(price.amount.to_string(), expected);
    }
}

#[test]
fn original_currency_above_the_sale_digits_still_selects_the_offer() {
    let frame = store_frame(include_str!("compact-11699.txt"), (131, 10));
    assert!(matches!(
        frame.offer(),
        Some(pricelens::Offer::Discount { .. })
    ));
}

#[test]
fn background_above_the_shorter_original_price_is_not_a_hover() {
    let frame = store_frame(include_str!("card-11699.txt"), (70, 6));
    assert_eq!(frame.offer(), None);
}

// Reuse the store glyphs, right-aligning the two prices in separate rows.
fn stacked_card(data: &str, split: usize, right: usize) -> Frame {
    let card = store_frame(data, (0, 0));
    let mut frame = steam_view(&[]);
    for (y, row) in card.pixels.chunks_exact(card.width).enumerate() {
        let upper = y * frame.width + 200 - split;
        frame.pixels[upper + 55..upper + split].copy_from_slice(&row[55..split]);
        frame.pixels[y * frame.width + 62..y * frame.width + 114].copy_from_slice(&row[..52]);
    }
    for (y, row) in card.pixels.chunks_exact(card.width).enumerate().skip(6) {
        let lower = (y + 16) * frame.width + 200 - (right - split);
        frame.pixels[lower..lower + right - split].copy_from_slice(&row[split..right]);
    }
    frame
}

fn assert_discount_at(frame: &mut Frame, point: (usize, usize), expected: [&str; 3]) {
    frame.pointer = point;
    let result = frame.offer();
    let Some(pricelens::Offer::Discount {
        before,
        after,
        savings,
    }) = result
    else {
        panic!("at {point:?}: {result:?}");
    };
    assert_eq!(
        [before.amount, after.amount, savings].map(|a| a.to_string()),
        expected,
        "at {point:?}"
    );
}

#[test]
fn hovering_either_stacked_price_compares_the_same_offer() {
    let mut frame = stacked_card(include_str!("card-11699.txt"), 116, 188);
    for y in [12, 28] {
        assert_discount_at(&mut frame, (170, y), ["17999 KZT", "11699 KZT", "6300 KZT"]);
    }
}

#[test]
fn watching_stacked_prices_includes_changes_to_the_other_row() {
    for (pointer, other) in [((154, 12), (199, 31)), ((197, 28), (154, 12))] {
        let mut frame = stacked_card(include_str!("card-190.txt"), 110, 158);
        frame.pointer = pointer;
        let mut frame = frame.with_context(|| None).unwrap();
        let watched = frame.price_region().unwrap();
        frame.pixels[other.1 * frame.width + other.0] ^= 1;
        assert_ne!(frame.price_region().unwrap().pixels, watched.pixels);
        assert_discount_at(&mut frame, pointer, ["1900 KZT", "190 KZT", "1710 KZT"]);
    }
}

#[test]
fn stacked_search_prices_use_the_amounts_even_with_a_rounded_percentage() {
    let card = store_frame(include_str!("compact-14515.txt"), (0, 0));
    let mut frame = steam_view(&[]);
    for (y, row) in card.pixels.chunks_exact(card.width).enumerate() {
        let upper = y * frame.width + 115;
        if y < 24 {
            frame.pixels[upper..upper + 85].copy_from_slice(&row[51..136]);
        }
        if y >= 10 {
            let lower = (y + 16) * frame.width + 118;
            frame.pixels[lower..lower + 82].copy_from_slice(&row[142..224]);
        }
    }
    let badge = synthetic("-43%", 17, 0);
    for row in frame.pixels.chunks_exact_mut(frame.width).take(43) {
        row[50..110].fill(154);
    }
    for (row, glyphs) in frame
        .pixels
        .chunks_exact_mut(frame.width)
        .skip(9)
        .zip(badge.pixels.chunks_exact(badge.width))
    {
        for (pixel, ink) in row[50..110].iter_mut().zip(glyphs) {
            *pixel -= ink / 2;
        }
    }
    // Search results have a lighter background than store cards.
    for row in frame.pixels.chunks_exact_mut(frame.width).take(25) {
        for pixel in &mut row[110..] {
            *pixel = 32 + (u16::from(*pixel) * 114 / 146) as u8;
        }
    }
    for y in [16, 33] {
        assert_discount_at(
            &mut frame,
            (170, y),
            ["25465 KZT", "14515 KZT", "10950 KZT"],
        );
    }
}

#[test]
fn a_stacked_offer_needs_both_complete_rows_in_the_capture() {
    for (y, start, end) in [(28, 9, 50), (12, 0, 33)] {
        let mut full = stacked_card(include_str!("card-11699.txt"), 116, 188);
        full.pointer = (170, y);
        let clipped = Frame {
            pixels: full.pixels[start * full.width..end * full.width].to_vec(),
            width: full.width,
            pointer: (170, y - start),
        };
        assert!(!matches!(
            clipped.offer(),
            Some(pricelens::Offer::Discount { .. })
        ));
        let expanded = clipped.with_context(|| Some(full)).unwrap();
        assert!(
            matches!(expanded.offer(), Some(pricelens::Offer::Discount { .. })),
            "at {y}"
        );
    }
}

#[test]
fn a_stacked_offer_ignores_the_badge_gap_and_neighbouring_edition() {
    let mut frame = stacked_card(include_str!("card-11699.txt"), 116, 188);
    for point in [(75, 12), (130, 12), (170, 19), (170, 21), (210, 28)] {
        frame.pointer = point;
        assert_eq!(frame.offer(), None, "{point:?}");
    }
    // Keep the stroke and shift the bright row down to the next offer.
    frame
        .pixels
        .copy_within(22 * frame.width..36 * frame.width, 44 * frame.width);
    frame.pixels[22 * frame.width..36 * frame.width].fill(0);
    frame.pointer = (170, 50);
    assert!(matches!(frame.offer(), Some(pricelens::Offer::Single(_))));
    frame.pointer = (170, 12);
    assert!(!matches!(
        frame.offer(),
        Some(pricelens::Offer::Discount { .. })
    ));
}

#[test]
fn unreadable_stacked_prices_are_not_recovered_from_the_percentage() {
    for (rows, cols, y) in [(10..18, 192..200, 28), (22..35, 190..200, 12)] {
        let mut frame = stacked_card(include_str!("card-11699.txt"), 116, 188);
        for row in rows {
            frame.pixels[row * frame.width + cols.start..row * frame.width + cols.end].fill(0);
        }
        frame.pointer = (170, y);
        assert!(matches!(
            frame.offer(),
            Some(pricelens::Offer::Single(_)) | None
        ));
    }
}

fn stacked_with_sale(text: &str) -> Frame {
    let mut frame = stacked_card(include_str!("card-11699.txt"), 116, 188);
    let price = synthetic(text, 18, 30);
    let right = price
        .pixels
        .chunks_exact(price.width)
        .filter_map(|row| row.iter().rposition(|&v| v >= 128))
        .max()
        .unwrap()
        + 1;
    let top = price.pixels.iter().position(|&v| v >= 128).unwrap() / price.width;
    frame.pixels[22 * frame.width..].fill(0);
    for (y, row) in price.pixels.chunks_exact(price.width).skip(top).enumerate() {
        let end = (22 + y) * frame.width + 200;
        frame.pixels[end - right..end].copy_from_slice(&row[..right]);
    }
    frame
}

#[test]
fn a_short_stacked_sale_can_start_beyond_the_first_original_digit() {
    let mut frame = stacked_with_sale("99 ₸");
    // The following offer has a longer line directly under the pointer.
    for row in frame.pixels.chunks_exact_mut(frame.width).skip(50).take(10) {
        row[147..152].fill(255);
    }
    for point in [(148, 12), (180, 28)] {
        assert_discount_at(&mut frame, point, ["17999 KZT", "99 KZT", "17900 KZT"]);
        let watched = frame.price_region().unwrap();
        assert!(watched.pointer.0 >= point.0 - 148);
        assert!(watched.pointer.1 >= point.1 - 12);
        assert!(watched.vertical_span().1 > 28 - point.1);
    }
}

#[test]
fn stacked_prices_accept_decimal_points_but_do_not_mix_currencies() {
    for text in ["510.25 ₸", "510.25 ₽"] {
        let mut frame = stacked_with_sale(text);
        for y in [12, 28] {
            frame.pointer = (170, y);
            match frame.offer() {
                Some(pricelens::Offer::Discount {
                    before,
                    after,
                    savings,
                }) if text.ends_with('₸') => {
                    assert_eq!(before.amount.minor, 1799900);
                    assert_eq!(after.amount.minor, 51025);
                    assert_eq!(savings.minor, 1748875);
                }
                Some(pricelens::Offer::Single(r)) if text.ends_with('₽') => {
                    assert_eq!(
                        r.amount.currency,
                        if y == 12 {
                            Currency::KZT
                        } else {
                            Currency::RUB
                        }
                    );
                }
                result => panic!("{text} at {y}: {result:?}"),
            }
        }
    }
}

#[test]
fn watching_either_price_includes_changes_to_the_other() {
    for (x, other) in [(70, 150), (183, 70)] {
        let frame = store_frame(include_str!("card-11699.txt"), (x, 12))
            .with_context(|| None)
            .unwrap();
        let region = frame.price_region().unwrap();
        let left = x - region.pointer.0;
        assert!((left..left + region.width).contains(&other));
        assert!(matches!(
            frame.offer(),
            Some(pricelens::Offer::Discount { .. })
        ));
    }
}

#[test]
fn a_sale_next_to_another_edition_keeps_its_own_prices() {
    let card = store_frame(include_str!("card-11699.txt"), (70, 12));
    let mut frame = steam_view(&[(205, 0, "510 ₽", 18)]);
    for (row, source) in frame
        .pixels
        .chunks_exact_mut(frame.width)
        .zip(card.pixels.chunks_exact(card.width))
    {
        row[..card.width].copy_from_slice(source);
    }
    frame.pointer = (220, 12);
    let Some(pricelens::Offer::Single(price)) = frame.offer() else {
        panic!("expected one edition")
    };
    assert_eq!(price.amount.to_string(), "510 RUB");
    frame.pointer = (150, 12);
    let Some(pricelens::Offer::Discount { before, after, .. }) = frame.offer() else {
        panic!("expected a discount")
    };
    assert_eq!(before.amount.to_string(), "17999 KZT");
    assert_eq!(after.amount.to_string(), "11699 KZT");
    frame.pointer = (30, 12);
    assert_eq!(frame.offer(), None);
}

#[test]
fn nearby_offers_and_a_percentage_do_not_form_a_discount() {
    let mut frame = steam_view(&[
        (10, 0, "−25 %", 18),
        (110, 0, "800 ₽", 18),
        (180, 0, "510 ₽", 18),
    ]);
    for (x, expected) in [(125, "800 RUB"), (195, "510 RUB")] {
        frame.pointer = (x, 14);
        let Some(pricelens::Offer::Single(price)) = frame.offer() else {
            panic!("at {x}")
        };
        assert_eq!(price.amount.to_string(), expected);
    }
    frame.pointer = (30, 14);
    assert_eq!(frame.offer(), None);
}

#[test]
fn expanded_preview_shades_both_prices_of_the_discount() {
    let mut frame = store_frame(include_str!("card-11699.txt"), (150, 12));
    for (dy, peak) in [
        137u16, 151, 165, 180, 192, 204, 213, 222, 227, 232, 239, 243, 247,
    ]
    .into_iter()
    .enumerate()
    {
        let start = (6 + dy) * frame.width;
        for pixel in &mut frame.pixels[start..start + frame.width] {
            *pixel = (u16::from(*pixel) * peak / 255) as u8;
        }
    }
    for x in [70, 150] {
        frame.pointer.0 = x;
        let Some(pricelens::Offer::Discount { before, after, .. }) = frame.offer() else {
            panic!("missing comparison at {x}")
        };
        assert_eq!(before.amount.to_string(), "17999 KZT");
        assert_eq!(after.amount.to_string(), "11699 KZT");
    }
    erase_currency(&mut frame, 108..116);
    assert!(matches!(
        frame.offer(),
        Some(pricelens::Offer::Recovered {
            role: pricelens::PriceRole::After,
            percent: 35,
            ..
        })
    ));
}

#[test]
fn compact_discount_allows_the_currency_bar_to_extend_past_the_strike() {
    let mut frame = store_frame(include_str!("compact-11699.txt"), (184, 17));
    // The antialiased edge of the top bar can outlast the diagonal by one column.
    frame.pixels[11 * frame.width + 137] = 75;
    for x in [70, 184] {
        frame.pointer.0 = x;
        let Some(pricelens::Offer::Discount {
            before,
            after,
            savings,
        }) = frame.offer()
        else {
            panic!("missing comparison at {x}")
        };
        assert_eq!(before.amount.to_string(), "17999 KZT");
        assert_eq!(after.amount.to_string(), "11699 KZT");
        assert_eq!(savings.to_string(), "6300 KZT");
    }
}

#[test]
fn both_prices_on_the_same_store_card_give_the_same_comparison() {
    for (data, original, sale) in [
        (include_str!("card-11699.txt"), 17999, 11699),
        (include_str!("card-190.txt"), 1900, 190),
        (include_str!("card-32199.txt"), 45999, 32199),
        (include_str!("compact-11699.txt"), 17999, 11699),
        (include_str!("compact-32199.txt"), 45999, 32199),
        (include_str!("compact-13999.txt"), 34999, 13999),
        (include_str!("compact-14515.txt"), 25465, 14515),
    ] {
        let compact = data.lines().count() > 25;
        for x in [70, if compact { 184 } else { 130 }] {
            let frame = store_frame(data, (x, if compact { 17 } else { 12 }));
            let Some(pricelens::Offer::Discount {
                before,
                after,
                savings,
            }) = frame.offer()
            else {
                panic!("no comparison for {sale} at {x}");
            };
            assert_eq!(before.amount.to_string(), format!("{original} KZT"));
            assert_eq!(after.amount.to_string(), format!("{sale} KZT"));
            assert_eq!(savings.to_string(), format!("{} KZT", original - sale));
        }
    }
}

#[test]
fn sale_prices_next_to_diagonally_crossed_out_amounts() {
    for (data, first, last, expected) in [
        (include_str!("card-11699.txt"), 121, 183, 11699),
        (include_str!("card-32199.txt"), 124, 188, 32199),
        (include_str!("card-190.txt"), 116, 153, 190),
    ] {
        for x in [first, (first + last) / 2, last] {
            let frame = store_frame(data, (x, 12));
            assert_eq!(
                frame.reading(),
                Some(pricelens::Reading {
                    amount: Amount {
                        minor: expected * 100,
                        currency: Currency::KZT
                    },
                    warning: None
                }),
                "{expected} at {x}"
            );
        }
    }
}

#[test]
fn compact_store_prices_with_decimal_comma() {
    for (data, expected) in [
        (include_str!("compact-11699.txt"), 11699),
        (include_str!("compact-32199.txt"), 32199),
        (include_str!("compact-13999.txt"), 13999),
        (include_str!("compact-14515.txt"), 14515),
        (include_str!("compact-20199.txt"), 20199),
    ] {
        let mut frame = store_frame(data, (144, 17));
        for x in [144, 184, 206, 219] {
            frame.pointer.0 = x;
            assert_eq!(
                frame.recognize(),
                Some(Amount {
                    minor: expected * 100,
                    currency: Currency::KZT
                }),
                "{expected} at {x}"
            );
        }
    }
}

#[test]
fn compact_free_game_has_no_amount() {
    assert_eq!(
        store_frame(include_str!("compact-0.txt"), (184, 17)).reading(),
        None
    );
}

#[test]
fn card_badge_belongs_to_the_crossed_and_bright_price_slots() {
    use pricelens::{Offer, PriceRole};
    for (x, missing, expected, role) in [
        (150, 108..116, "11699 KZT", PriceRole::After),
        (70, 177..190, "17999 KZT", PriceRole::Before),
    ] {
        let mut frame = store_frame(include_str!("card-11699.txt"), (x, 12));
        erase_currency(&mut frame, missing);
        let result = frame.offer();
        let Some(Offer::Recovered {
            reading,
            role: actual,
            percent: 35,
            ..
        }) = result
        else {
            panic!("{x} {result:?}");
        };
        assert_eq!(actual, role);
        assert_eq!(reading.amount.to_string(), expected);
    }
}

#[test]
fn an_unreadable_original_needs_its_own_percentage() {
    use pricelens::{Offer, PriceRole};
    for (data, percent) in [
        (include_str!("card-190.txt"), 90),
        (include_str!("card-32199.txt"), 30),
    ] {
        let mut frame = store_frame(data, (145, 12));
        erase_currency(&mut frame, 104..114);
        let offer = frame.offer();
        assert!(
            matches!(offer, Some(Offer::Recovered { role: PriceRole::After, percent: p, .. }) if p == percent),
            "{offer:?}"
        );
        for row in frame.pixels.chunks_exact_mut(frame.width) {
            row[..52].fill(0);
        }
        assert!(matches!(frame.offer(), Some(Offer::Single(_))));
    }
}

#[test]
fn a_badge_separated_from_the_offer_does_not_restore_a_price() {
    let mut frame = store_frame(include_str!("card-11699.txt"), (150, 12));
    erase_currency(&mut frame, 108..116);
    let watched = frame.price_region().unwrap();
    assert_eq!(watched.pointer.0, 150);
    // The bottom margin of the badge participates in checking its shape.
    assert!(watched.vertical_span().1 > 20 - frame.pointer.1);
    let shifted = Frame {
        width: frame.width + 40,
        pointer: (190, 12),
        pixels: frame
            .pixels
            .chunks_exact(frame.width)
            .flat_map(|row| {
                row[..52]
                    .iter()
                    .copied()
                    .chain([0; 40])
                    .chain(row[52..].iter().copied())
            })
            .collect(),
    };
    let Some(pricelens::Offer::Single(price)) = shifted.offer() else {
        panic!("expected only the selected price");
    };
    assert_eq!(price.amount.to_string(), "11699 KZT");
}

fn erase_currency(frame: &mut Frame, columns: std::ops::Range<usize>) {
    // Leave the diagonal stroke above the currency intact.
    for row in frame.pixels.chunks_exact_mut(frame.width).skip(10) {
        row[columns.clone()].fill(0);
    }
}
