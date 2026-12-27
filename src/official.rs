use crate::{DirectRates, Rate};
use chrono::NaiveDate;
use roxmltree::{Document, Node};

impl Rate {
    pub fn manual(text: &str) -> Option<Self> {
        per_unit(text.trim(), if text.contains(',') { ',' } else { '.' }, 1)
    }

    /// Direct USD/RUB rate from the Bank of Russia XML_daily feed.
    pub fn from_cbr_daily(bytes: &[u8]) -> Option<Self> {
        // The feed uses Windows-1251. Only the unused currency names need Cyrillic.
        let xml = String::from_utf8_lossy(bytes);
        let doc = Document::parse(&xml).ok()?;
        let root = doc.root_element();
        let raw_date = root.attribute("Date")?;
        let date = NaiveDate::parse_from_str(raw_date, "%d.%m.%Y").ok()?;
        if !root.has_tag_name("ValCurs") || date.format("%d.%m.%Y").to_string() != raw_date {
            return None;
        }
        let mut records = root
            .children()
            .filter(|n| n.has_tag_name("Valute") && field(*n, "CharCode") == Some("USD"));
        let usd = records.next()?;
        if records.next().is_some() {
            return None;
        }
        let nominal = field(usd, "Nominal")?.parse().ok()?;
        let rate = per_unit(field(usd, "Value")?, ',', nominal)?;
        Some(rate.published(Bank::Cbr, date))
    }
}

impl DirectRates {
    pub fn from_nbk_rss(bytes: &[u8]) -> Self {
        let xml = String::from_utf8_lossy(bytes);
        let mut rates = Self::default();
        if let Ok(doc) = Document::parse(&xml) {
            for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
                rates.read_item(item);
            }
        } else {
            // A broken tag invalidates the document. Recover only complete,
            // independently parseable items delimited as in the NBK feed.
            for fragment in xml.split("<item>").skip(1) {
                if let Some((body, _)) = fragment.split_once("</item>")
                    && let Ok(doc) = Document::parse(&format!("<item>{body}</item>"))
                {
                    rates.read_item(doc.root_element());
                }
            }
        }
        rates
    }

    fn read_item(&mut self, item: Node<'_, '_>) {
        let target = match field(item, "title") {
            Some("RUB") => &mut self.rub_kzt,
            Some("USD") => &mut self.usd_kzt,
            _ => return,
        };
        if let Some(valid) = nbk_rate(item) {
            *target = Some(valid);
        }
    }
}

fn field<'a>(item: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let mut fields = item.children().filter(|n| n.has_tag_name(name));
    let field = fields.next()?;
    if fields.next().is_some() || field.children().count() != 1 {
        return None;
    }
    field.text().map(str::trim)
}

fn nbk_rate(item: Node<'_, '_>) -> Option<Rate> {
    let date = NaiveDate::parse_from_str(field(item, "pubDate")?, "%d.%m.%Y").ok()?;
    let nominal: u32 = field(item, "quant")?.parse().ok()?;
    let rate = per_unit(field(item, "description")?, '.', nominal)?;
    Some(rate.published(Bank::Nbk, date))
}

fn per_unit(value: &str, separator: char, nominal: u32) -> Option<Rate> {
    let (whole, fraction) = match value.split_once(separator) {
        Some(("", _)) | Some((_, "")) => return None,
        Some(parts) => parts,
        None => (value, ""),
    };
    let digits = format!("{whole}{fraction}");
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let numerator = digits.parse().ok()?;
    let denominator = nominal.checked_mul(10u32.checked_pow(fraction.len().try_into().ok()?)?)?;
    (numerator > 0 && denominator > 0).then_some(Rate::new(numerator, denominator))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    Nbk,
    Cbr,
}

impl Bank {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nbk => "НБК",
            Self::Cbr => "Банк России",
        }
    }

    pub fn parse_rates(self, bytes: &[u8]) -> DirectRates {
        match self {
            Self::Nbk => DirectRates::from_nbk_rss(bytes),
            Self::Cbr => DirectRates {
                usd_rub: Rate::from_cbr_daily(bytes),
                ..Default::default()
            },
        }
    }

    pub fn fetch(self) -> Option<Vec<u8>> {
        use std::{env, os::windows::process::CommandExt, path::PathBuf, process::Command};
        let url = match self {
            Self::Nbk => "https://nationalbank.kz/rss/rates_all.xml",
            Self::Cbr => "https://www.cbr.ru/scripts/XML_daily.asp",
        };
        let curl = PathBuf::from(env::var_os("SystemRoot")?).join(r"System32\curl.exe");
        let response = Command::new(curl)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .args([
                "--disable",
                "--fail",
                "--silent",
                "--max-time",
                "15",
                "--max-filesize",
                "1048576",
                url,
            ])
            .output();
        let Ok(output) = response else {
            eprintln!("Не удалось запустить системный curl.exe");
            return None;
        };
        output.status.success().then_some(output.stdout)
    }
}
