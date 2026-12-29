//! `view_asset` (E.md G2, the 0.1 client's `view_material`; 作者
//! 2026-12-17): the Agent really looks at a picture of the asset library, or
//! at up to [`MAX_PDF_PAGES`] pages of a PDF there, and gets a text answer.
//!
//! - The tool prepares the pictures and hands them to the runtime as a
//!   [`Look`]; the conversation's own model looks at them in a request of
//!   its own and only its words come back ([`dr_agent::look`]).
//! - An image is decoded (dr-view-material, HEIC and AVIF through the
//!   system) and a PDF page is rendered with hayro (with Drifting Sans for
//!   Chinese, Japanese and Korean text whose font the file lacks), both at
//!   most [`LONG_SIDE`] pixels on the long side, a PDF page at most
//!   [`MAX_PDF_SCALE`] pixels a point, then sent as JPEG at quality
//!   [`JPEG_QUALITY`] on white: the 0.1 client's sizes.
//! - Pages: `"3"` or `"2-4"` (also `–`, `~`, `至`, `到`), the first page when
//!   left out; a range longer than [`MAX_PDF_PAGES`] or past the end is cut.
//! - A model that cannot see pictures: nothing is prepared; the runtime
//!   answers that it cannot look ([`dr_agent::look::cannot_see`]).
//! - Only the in-app Agent has it: external MCP clients have no model here.

use std::sync::Arc;

use dr_agent::{
    ToolAccess, ToolCall, ToolContext, ToolDescriptor, ToolPolicy, look::Look, tools::ToolOutput,
};
use dr_view_material::media::{self, PdfDoc, Picture, Trouble};
use futures::{FutureExt as _, channel::oneshot, future::BoxFuture};
use serde_json::{Value, json};

pub const NAME: &str = "view_asset";
/// PDF pages one look takes, as in the 0.1 client.
pub const MAX_PDF_PAGES: usize = 4;
/// The long side of a picture sent (pixels).
pub const LONG_SIDE: u32 = 1600;
/// The most pixels a PDF point becomes.
pub const MAX_PDF_SCALE: f32 = 3.0;
pub const JPEG_QUALITY: u8 = 85;
/// The question when the Agent asks none (the 0.1 client's, in English).
pub const DEFAULT_QUESTION: &str =
    "Describe the whole picture, and transcribe word for word every text in it that can be read.";

pub fn descriptor() -> ToolDescriptor {
    ToolDescriptor {
        name: NAME.into(),
        revision: "view-asset-1".into(),
        description: format!(
            "Really look at a picture in the project's asset library, or at the pages of a PDF there (at most {MAX_PDF_PAGES}), and answer `question`: describe what is shown, read text in the picture or on a scanned page, compare details. The current conversation's model looks at the pictures (it needs a model that can see images); only its text answer comes back. For a PDF's text layer or an image's metadata use asset.read_content."
        ),
        input_schema: json!({
            "type":"object",
            "properties":{
                "asset":{"type":"string","minLength":1,"description":"The asset's name or id (asset.list)."},
                "question":{"type":"string","description":"What to find out from the picture; left out, it is described in full and its text transcribed."},
                "pages":{"type":"string","description":"PDF pages, such as \"3\" or \"2-4\"; left out, the first page."}
            },
            "required":["asset"],
            "additionalProperties":false
        }),
        access: ToolAccess::Read,
        policy: ToolPolicy::Local,
    }
}

fn error(code: &str, message: impl Into<String>) -> ToolOutput {
    ToolOutput::Error(json!({"error":{"code":code,"message":message.into()}}))
}

/// Pages `from..=to` (from 1) of a PDF with `count` pages, as 0.1 read them.
pub fn page_range(pages: Option<&Value>, count: usize) -> Result<(usize, usize), String> {
    let (from, to) = match pages {
        None | Some(Value::Null) => (1, None),
        Some(Value::Number(n)) => {
            let n = n.as_u64().ok_or("pages must be like \"3\" or \"2-4\"")? as usize;
            (n, None)
        }
        // 0.1: `^\s*(\d+)\s*(?:[-–~至到]\s*(\d+))?\s*$`.
        Some(Value::String(text)) => {
            let number = |s: &str| {
                let s = s.trim();
                (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| s.parse::<usize>().ok())
                    .flatten()
            };
            let (first, second) = match text.split_once(['-', '–', '~', '至', '到']) {
                Some((first, second)) => (first, Some(second)),
                None => (text.as_str(), None),
            };
            let from = number(first).ok_or("pages must be like \"3\" or \"2-4\"")?;
            let to = match second {
                Some(second) => Some(number(second).ok_or("pages must be like \"3\" or \"2-4\"")?),
                None => None,
            };
            (from, to)
        }
        Some(_) => return Err("pages must be like \"3\" or \"2-4\"".into()),
    };
    if from < 1 || to.is_some_and(|to| to < from) {
        return Err("pages must be like \"3\" or \"2-4\"".into());
    }
    if from > count {
        return Err(format!("this PDF has only {count} pages"));
    }
    let to = to.unwrap_or(from).min(from + MAX_PDF_PAGES - 1).min(count);
    Ok((from, to))
}

/// A picture as JPEG on white, at most [`LONG_SIDE`] on the long side.
pub fn jpeg(picture: &Picture) -> Result<Vec<u8>, String> {
    let bgra = picture
        .image
        .as_bytes(0)
        .ok_or("the picture has no pixels")?;
    let mut rgb = image::RgbImage::new(picture.width, picture.height);
    for (px, [b, g, r, a]) in rgb.pixels_mut().zip(bgra.as_chunks::<4>().0) {
        let a = u32::from(*a);
        let on_white = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
        *px = image::Rgb([on_white(*r), on_white(*g), on_white(*b)]);
    }
    let (w, h) = rgb.dimensions();
    if w.max(h) > LONG_SIDE {
        let k = LONG_SIDE as f32 / w.max(h) as f32;
        let (nw, nh) = (
            ((w as f32 * k).round() as u32).max(1),
            ((h as f32 * k).round() as u32).max(1),
        );
        rgb = image::imageops::resize(&rgb, nw, nh, image::imageops::FilterType::Triangle);
    }
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn trouble(trouble: Trouble) -> ToolOutput {
    match trouble {
        Trouble::Missing | Trouble::NotSynced => {
            error("unavailable", "this device does not have the asset's file")
        }
        Trouble::Image(_) => error("unavailable", "the image cannot be decoded"),
        Trouble::OpenPdf(_) => error("unavailable", "the PDF cannot be opened"),
        Trouble::LockedPdf => error("unavailable", "the PDF has a password"),
        Trouble::RenderPdf(_) => error("unavailable", "a page of the PDF cannot be rendered"),
    }
}

/// Run on a worker: the asset by name or id, then its pictures.
fn prepare(context: &ToolContext, arguments: &Value) -> dr_agent::Result<ToolOutput> {
    let Some(wanted) = arguments
        .get("asset")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(error("invalid", "asset (its name or id) is required"));
    };
    let question = arguments
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_QUESTION);
    let ws = context.workspace();
    let listed = ws
        .call(
            &context.actor,
            "asset.list",
            json!({"book": context.book.as_str()}),
        )
        .map_err(|e| dr_agent::Error::Tool(e.to_string()))?;
    let assets = listed["output"].as_array().cloned().unwrap_or_default();
    let found = match assets.iter().find(|a| a["id"] == wanted) {
        Some(asset) => vec![asset],
        None => {
            let key = wanted.to_lowercase();
            assets
                .iter()
                .filter(|a| {
                    a["name"]
                        .as_str()
                        .is_some_and(|n| !n.trim().is_empty() && n.trim().to_lowercase() == key)
                })
                .collect()
        }
    };
    let asset = match found.as_slice() {
        [asset] => *asset,
        [] => {
            return Ok(error(
                "not_found",
                format!("no asset named {wanted:?} in this book; asset.list lists them"),
            ));
        }
        many => {
            return Ok(error(
                "ambiguous",
                format!("{} assets are named {wanted:?}; give its id", many.len()),
            ));
        }
    };
    let (id, name, kind) = (
        asset["id"].as_str().unwrap_or_default().to_owned(),
        asset["name"].as_str().unwrap_or_default().to_owned(),
        asset["kind"].as_str().unwrap_or_default().to_owned(),
    );
    let mut result = json!({"asset": name, "id": id, "kind": kind});
    if kind != "image" && kind != "pdf" {
        return Ok(error("invalid", "only images and PDFs can be looked at"));
    }
    if !context.sees_images() {
        // The runtime says this model cannot look; nothing to prepare.
        return Ok(ToolOutput::Look(Look {
            prompt: String::new(),
            images: Vec::new(),
            result,
        }));
    }
    let lib = ws.library();
    let (images, about) = if kind == "image" {
        let picture = match media::read_image(lib, &id).and_then(|b| media::decode_image(&b)) {
            Ok(picture) => picture,
            Err(e) => return Ok(trouble(e)),
        };
        let bytes = jpeg(&picture).map_err(dr_agent::Error::Tool)?;
        (
            vec![Arc::<[u8]>::from(bytes)],
            format!("An image in the author's asset library: \u{201c}{name}\u{201d}."),
        )
    } else {
        let pdf = match media::read_pdf(lib, &id).and_then(PdfDoc::open) {
            Ok(pdf) => pdf,
            Err(e) => return Ok(trouble(e)),
        };
        let (from, to) = match page_range(arguments.get("pages"), pdf.pages.len()) {
            Ok(range) => range,
            Err(message) => return Ok(error("invalid", message)),
        };
        let mut images = Vec::new();
        for number in from..=to {
            if context.cancellation.is_cancelled() {
                return Err(dr_agent::Error::Tool("cancelled".into()));
            }
            let (w, h) = pdf.pages[number - 1];
            let scale = (LONG_SIDE as f32 / w.max(h).max(1.0)).min(MAX_PDF_SCALE);
            let picture = match pdf.render(number - 1, scale) {
                Ok(picture) => picture,
                Err(e) => return Ok(trouble(e)),
            };
            images.push(Arc::<[u8]>::from(
                jpeg(&picture).map_err(dr_agent::Error::Tool)?,
            ));
        }
        let pages = if from == to {
            from.to_string()
        } else {
            format!("{from}-{to}")
        };
        let count = pdf.pages.len();
        result["pages"] = pages.clone().into();
        result["page_count"] = count.into();
        (
            images,
            format!(
                "Page {pages} (of {count}) of the PDF \u{201c}{name}\u{201d} in the author's asset library."
            ),
        )
    };
    Ok(ToolOutput::Look(Look {
        prompt: format!("{about}\n\n{question}"),
        images,
        result,
    }))
}

pub fn execute(
    context: ToolContext,
    call: ToolCall,
) -> BoxFuture<'static, dr_agent::Result<ToolOutput>> {
    let (send, receive) = oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("dr-view-asset".into())
        .spawn(move || {
            let result = prepare(&context, &call.arguments);
            // The worker holds the context, and with it the library, until
            // it is done reading.
            drop(context);
            let _ = send.send(result);
        });
    async move {
        spawned.map_err(|e| dr_agent::Error::Tool(e.to_string()))?;
        receive
            .await
            .map_err(|_| dr_agent::Error::Tool("view_asset worker failed".into()))?
    }
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_read_as_the_0_1_client_read_them() {
        let range = |p: Value, n| page_range(Some(&p), n);
        assert_eq!(page_range(None, 9), Ok((1, 1)));
        assert_eq!(range(json!("3"), 9), Ok((3, 3)));
        assert_eq!(range(json!(" 2 - 4 "), 9), Ok((2, 4)));
        assert_eq!(range(json!("2–4"), 9), Ok((2, 4)));
        assert_eq!(range(json!("2至3"), 9), Ok((2, 3)));
        assert_eq!(range(json!("2到3"), 9), Ok((2, 3)));
        assert_eq!(range(json!("2~3"), 9), Ok((2, 3)));
        assert_eq!(range(json!(5), 9), Ok((5, 5)));
        // At most four pages, never past the end.
        assert_eq!(range(json!("1-9"), 9), Ok((1, 4)));
        assert_eq!(range(json!("8-12"), 9), Ok((8, 9)));
        assert_eq!(
            range(json!("10"), 9),
            Err("this PDF has only 9 pages".into())
        );
        for bad in [json!("0"), json!("4-2"), json!("two"), json!(""), json!(-1)] {
            assert!(range(bad.clone(), 9).is_err(), "{bad}");
        }
    }
}
