//! The picture of a page, for a model that reads scans.

use copilot_core::shared::constants::{SCAN_PICTURE_MAX_BYTES, SCAN_SIDES_PX};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

/// Page `number`, from 1, as a PNG. Its size does not depend on what the file claims, so a page
/// of any size takes the same memory.
pub(crate) fn picture(bytes: Vec<u8>, number: u32) -> Option<Vec<u8>> {
    let pdf = Pdf::new(bytes).ok()?;
    let index = usize::try_from(number).ok()?.checked_sub(1)?;
    let page = pdf.pages().get(index)?;
    let (width, height) = page.render_dimensions();
    let longest = width.max(height);
    if !longest.is_finite() || width.min(height) <= 0.0 {
        return None;
    }
    let cache = RenderCache::new();
    SCAN_SIDES_PX.iter().find_map(|side| {
        let scale = f32::from(*side) / longest;
        let settings = PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        };
        let picture = render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &settings,
        );
        let picture = picture.into_png().ok()?;
        (picture.len() <= SCAN_PICTURE_MAX_BYTES).then_some(picture)
    })
}
