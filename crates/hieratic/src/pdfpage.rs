//! Pages of PDF files as pictures. The sibling project for PDF reads and
//! draws them, with all the limits that takes; scripts, links and whatever
//! else is in such a file stay behind. Word gets a PNG.

use std::borrow::Cow;
use std::time::Instant;

/// Whether data is a PDF file. Some have a few bytes before their beginning.
pub(crate) fn is_pdf(data: &[u8]) -> bool {
    let start = &data[..data.len().min(1024)];
    start.windows(5).any(|w| w == b"%PDF-")
}

/// A picture as it is, or the page of a PDF file as a PNG with notes about
/// what was left out. `left` is how many dots of pictures may still be read.
pub(crate) fn drawn<'a>(
    data: &'a [u8],
    page: Option<u32>,
    left: &mut u64,
    until: Option<Instant>,
) -> Result<(Cow<'a, [u8]>, Vec<String>), String> {
    if !is_pdf(data) {
        return Ok((Cow::Borrowed(data), Vec::new()));
    }
    let (png, notes) = paint(data, page.unwrap_or(1), left, until)?;
    Ok((Cow::Owned(png), notes))
}

#[cfg(not(feature = "pdf-pages"))]
fn paint(
    _: &[u8],
    _: u32,
    _: &mut u64,
    _: Option<Instant>,
) -> Result<(Vec<u8>, Vec<String>), String> {
    Err("this build does not draw pages of PDF files; save the page as a picture".into())
}

#[cfg(feature = "pdf-pages")]
fn paint(
    data: &[u8],
    page: u32,
    left: &mut u64,
    until: Option<Instant>,
) -> Result<(Vec<u8>, Vec<String>), String> {
    use std::time::Duration;

    /// Dots for each inch: what print asks for.
    const FINE: f64 = 300.0;
    /// The most dots of a page.
    const MOST: f64 = 16.0e6;
    /// The longest side in points: what Word can place.
    const LONGEST: f64 = 1584.0;
    /// The longest time for one page, for all steps of drawing it together.
    const TIME: Duration = Duration::from_secs(10);

    if page == 0 {
        return Err("the pages of a PDF file are counted from 1".into());
    }
    let mut files = medu::Files::new();
    files.insert("page.pdf", data.to_vec());
    // It asks for a font even where there is no text to set.
    let mut fonts = medu::FontBook::empty();
    let [plain, _] = iteru::font::bundled_files();
    fonts.add_bytes(std::sync::Arc::new(plain));
    // The page is measured twice and then drawn: one end for the three, and
    // none of them later than the document may take.
    let end = Instant::now() + TIME;
    let end = until.map_or(end, |until| until.min(end));
    let time = || medu::Limits {
        max_time: Some(end.saturating_duration_since(Instant::now())),
        max_pages: 4,
        max_rounds: 2,
        max_page_pixels: 2 * MOST as u64,
        ..medu::Limits::default()
    };
    // A page as wide as said, with the one of the file over all of it.
    let sheet = |width: f64, own: bool| {
        let mut image = serde_json::json!({ "type": "image", "src": "page.pdf", "page": page });
        if !own {
            image["width"] = "100%".into();
        }
        let page = serde_json::json!({ "width": width, "height": "auto", "margin": 0 });
        serde_json::json!({ "medu": 1, "page": page, "content": [image] }).to_string()
    };
    let wrong = |e: medu::Error| {
        let said = match e {
            // The place is one in the sheet made here, not in the document.
            medu::Error::Invalid(mut problems) if !problems.is_empty() => {
                problems.swap_remove(0).message
            }
            e => e.to_string(),
        };
        let why = ["cannot be shown: ", "cannot be read: "]
            .iter()
            .find_map(|w| said.rsplit_once(w))
            .map_or(said.as_str(), |(_, why)| why);
        format!("the PDF cannot be shown: {why}")
    };
    let height = |width: f64, own: bool| {
        let limits = time();
        let doc = medu::parse(&sheet(width, own), &limits).map_err(wrong)?;
        let layout = medu::layout_with_files(&doc, &fonts, &files, &limits).map_err(wrong)?;
        let page = layout.pages.first();
        let high = page.map_or(0.0, |p| p.frame.size.h);
        if high.is_finite() && high > 0.0 {
            Ok(high)
        } else {
            Err("the PDF cannot be shown: its page has no size".to_owned())
        }
    };
    // How high it is by itself, and how high for a known width: that gives
    // its own width.
    let high = height(100_000.0, true)?;
    let shape = height(1000.0, false)? / 1000.0;
    let wide = high / shape;
    let scale = (LONGEST / wide.max(high)).min(1.0);
    let (wide, high) = (wide * scale, high * scale);
    let inches = wide / 72.0 * (high / 72.0);
    let fine = FINE.min((MOST / inches.max(1e-6)).sqrt()).max(20.0).floor();
    let dots = (inches * fine * fine) as u64;
    *left = left
        .checked_sub(dots)
        .ok_or("the pictures of the document have too many dots together")?;
    let limits = time();
    let sheet = sheet(wide, false);
    let input = medu::Input {
        json: &sheet,
        data: None,
        fonts: &fonts,
        files: &files,
        limits: &limits,
    };
    let options = medu::PageOptions {
        format: medu::PageFormat::Png { ppi: fine },
        ..medu::PageOptions::default()
    };
    let mut made = None;
    let done = medu::render_pages(&input, &options, &mut |_, _, file| {
        made.get_or_insert(file);
        Ok(())
    })
    .map_err(wrong)?;
    let mut notes = done.warnings;
    for note in &mut notes {
        *note = note.replace("the PDF \"page.pdf\"", "the PDF");
    }
    notes.truncate(10);
    made.map(|png| (png, notes))
        .ok_or_else(|| "the PDF cannot be shown: it has no page".to_owned())
}
