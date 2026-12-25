//! The app's logo, in the variant that suits the appearance.

use gpui::{Image, ImageFormat, Img, Pixels, Styled as _, img};
use std::sync::{Arc, LazyLock};

fn load(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

static DARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    load(include_bytes!(
        "../../../../assets/img/R&A-Velocity-Send-dark-256.png"
    ))
});
static LIGHT: LazyLock<Arc<Image>> = LazyLock::new(|| {
    load(include_bytes!(
        "../../../../assets/img/R&A-Velocity-Send-light-256.png"
    ))
});

/// The square logo, `side` wide and high.
pub fn logo(dark: bool, side: Pixels) -> Img {
    let image = if dark { &DARK } else { &LIGHT };
    img(Arc::clone(image)).flex_none().size(side)
}
