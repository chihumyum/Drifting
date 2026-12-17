//! The image files bundled with the built-in samples: the public-domain 1894
//! Hugh Thomson illustrations of *Pride and Prejudice*, five plates and two
//! portrait crops (`books/README.md`, `ASSET_PROVENANCE.md`).
//!
//! A sample definition names its images (`illustrations`, by `name`); the
//! lay-out records each as a file of the book ([`crate::layout`]), and
//! [`write_bundled_files`] stores the bytes of every file a written sample
//! has, matched by SHA-256.

use dr_doc::v3::BookViewV3;
use dr_store::Library;
use dr_store::asset::{Variant, VariantBytes};

/// One bundled JPEG: the source bytes (which double as the display
/// variant) and the thumbnail, with their pixel sizes.
pub struct BundledImage {
    /// The definition's `illustrations[].name` and the file stem in
    /// `books/pride-and-prejudice/`.
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub display: &'static [u8],
    pub thumbnail_width: u32,
    pub thumbnail_height: u32,
    pub thumbnail: &'static [u8],
}

macro_rules! image {
    ($name:literal, $w:literal x $h:literal, thumbnail $tw:literal x $th:literal) => {
        BundledImage {
            name: $name,
            width: $w,
            height: $h,
            display: include_bytes!(concat!("../books/pride-and-prejudice/", $name, ".jpg")),
            thumbnail_width: $tw,
            thumbnail_height: $th,
            thumbnail: include_bytes!(concat!(
                "../books/pride-and-prejudice/",
                $name,
                ".thumbnail.jpg"
            )),
        }
    };
}

/// Every bundled image, in the order of the *Pride and Prejudice*
/// definition: the five plates, then Elizabeth's and Darcy's portraits.
pub static BUNDLED: &[BundledImage] = &[
    image!("mr-and-mrs-bennet", 613 x 760, thumbnail 290 x 360),
    image!("she-is-tolerable", 652 x 760, thumbnail 309 x 360),
    image!("never-read-novels", 498 x 760, thumbnail 236 x 360),
    image!("hearing-herself-called", 760 x 621, thumbnail 360 x 294),
    image!("after-a-short-survey", 484 x 760, thumbnail 229 x 360),
    image!("portrait-elizabeth", 300 x 380, thumbnail 158 x 200),
    image!("portrait-darcy", 340 x 430, thumbnail 158 x 200),
];

/// The bundled image a definition names.
pub fn bundled(name: &str) -> Option<&'static BundledImage> {
    BUNDLED.iter().find(|i| i.name == name)
}

/// The SHA-256 (lower-case hex) of an image's source bytes, as its file
/// record and the asset store have it.
pub fn sha256(image: &BundledImage) -> String {
    dr_store::digest::sha256_hex(image.display)
}

/// Store the bytes (source, display, thumbnail) of every file of `book`
/// that is a bundled image, skipping any already stored. A file that is
/// not bundled is left alone.
pub fn write_bundled_files(
    lib: &Library,
    book: &BookViewV3<'_>,
) -> std::result::Result<(), crate::WriteError> {
    let book_id = book.book_id().as_str();
    let hashes: Vec<(String, &BundledImage)> = BUNDLED.iter().map(|i| (sha256(i), i)).collect();
    for asset in book.assets_raw() {
        let Some((_, image)) = hashes.iter().find(|(h, _)| *h == asset.sha256) else {
            continue;
        };
        if lib.asset(asset.id.as_str(), Variant::Source)?.is_some() {
            continue;
        }
        // Bundled with the app, not the author adding an attachment: not
        // asked of Hosted's quota (dr-store's `AssetGate`).
        let mut pending = lib.begin_asset_import_unchecked(book_id, asset.id.as_str())?;
        let display = VariantBytes {
            bytes: image.display.to_vec(),
            mime: "image/jpeg".into(),
            ext: "jpg".into(),
            width: image.width,
            height: image.height,
        };
        let thumbnail = VariantBytes {
            bytes: image.thumbnail.to_vec(),
            mime: "image/jpeg".into(),
            ext: "jpg".into(),
            width: image.thumbnail_width,
            height: image.thumbnail_height,
        };
        if let Err(e) = pending
            .write_variant(Variant::Source, &display)
            .and_then(|_| pending.write_variant(Variant::Display, &display))
            .and_then(|_| pending.write_variant(Variant::Thumbnail, &thumbnail))
        {
            let _ = pending.abandon();
            return Err(e.into());
        }
        pending.commit()?;
    }
    Ok(())
}
