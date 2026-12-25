//! Image scaling for thumbnails and small icons, plus the caches the cards draw from.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSBitmapImageRepPropertyKey, NSCompositingOperation,
    NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSImageCompressionFactor,
    NSImageInterpolation, NSImageRep, NSView, NSWorkspace,
};
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSRect, NSSize, NSString};

use crate::draw::{Rgba, fill_rrect, rect};
use crate::objc::ns;

/// Draws into a new bitmap of the given pixel size. The closure draws in pixel coordinates.
pub fn render(px_w: isize, px_h: isize, draw: impl FnOnce()) -> Option<Retained<NSBitmapImageRep>> {
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            px_w,
            px_h,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    context.setImageInterpolation(NSImageInterpolation::High);
    draw();
    NSGraphicsContext::restoreGraphicsState_class();
    Some(rep)
}

fn draw_rep(rep: &NSImageRep, dst: NSRect) {
    unsafe {
        rep.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            dst,
            NSRect::ZERO,
            NSCompositingOperation::Copy,
            1.0,
            false,
            None,
        );
    }
}

/// Draws a bitmap over what is there already.
pub fn draw_over(rep: &NSImageRep, dst: NSRect) {
    unsafe {
        rep.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            dst,
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
            false,
            None,
        );
    }
}

/// Writes a picture of the given pixel size to a file. The closure gets its whole area.
pub fn write_png(path: &str, px_w: isize, px_h: isize, draw: impl FnOnce(NSRect)) {
    let whole = rect(0.0, 0.0, px_w as f64, px_h as f64);
    let rep = render(px_w, px_h, || draw(whole));
    if let Some(png) = rep.and_then(|rep| png_data(&rep)) {
        png.writeToFile_atomically(&ns(path), true);
    }
}

/// Writes a picture of a view in front of a plain background.
pub fn view_png(path: &str, view: &NSView, background: Rgba) {
    let bounds = view.bounds();
    let Some(cache) = view.bitmapImageRepForCachingDisplayInRect(bounds) else {
        return;
    };
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &cache);
    write_png(path, cache.pixelsWide(), cache.pixelsHigh(), |whole| {
        fill_rrect(whole, 0.0, background);
        draw_over(&cache, whole);
    });
}

/// Pixel size of encoded image data, and a JPEG thumbnail whose long side is at most max_px.
pub fn thumbnail(data: &NSData, max_px: f64) -> Option<((isize, isize), Retained<NSData>)> {
    let source = NSBitmapImageRep::imageRepWithData(data)?;
    let (w, h) = (source.pixelsWide(), source.pixelsHigh());
    if w <= 0 || h <= 0 {
        return None;
    }
    let scale = (max_px / (w.max(h) as f64)).min(1.0);
    let (tw, th) = (
        ((w as f64) * scale).round().max(1.0),
        ((h as f64) * scale).round().max(1.0),
    );
    let small = render(tw as isize, th as isize, || {
        draw_rep(&source, rect(0.0, 0.0, tw, th))
    })?;
    let quality = NSNumber::new_f64(0.82);
    let properties = NSDictionary::<NSBitmapImageRepPropertyKey, AnyObject>::from_slices(
        &[unsafe { NSImageCompressionFactor }],
        &[&*quality as &AnyObject],
    );
    let jpeg = unsafe {
        small.representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties)
    }?;
    Some(((w, h), jpeg))
}

/// Re-encodes image data (for example TIFF) as PNG.
pub fn to_png(data: &NSData) -> Option<Retained<NSData>> {
    let source = NSBitmapImageRep::imageRepWithData(data)?;
    png_data(&source)
}

pub fn png_data(rep: &NSBitmapImageRep) -> Option<Retained<NSData>> {
    let properties = NSDictionary::<NSBitmapImageRepPropertyKey, AnyObject>::new();
    unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties) }
}

/// A copy of the image rendered at a small size. Icons from the system carry many large
/// representations, and keeping only the size that is drawn saves memory.
fn shrink(image: &NSImage, points: f64) -> Retained<NSImage> {
    let px = (points * 2.0) as isize;
    let out = NSImage::initWithSize(NSImage::alloc(), NSSize::new(points, points));
    let rep = render(px, px, || {
        let whole = rect(0.0, 0.0, px as f64, px as f64);
        image.drawInRect_fromRect_operation_fraction(
            whole,
            NSRect::ZERO,
            NSCompositingOperation::Copy,
            1.0,
        );
    });
    match rep {
        Some(rep) => {
            rep.setSize(NSSize::new(points, points));
            out.addRepresentation(&rep);
            out
        }
        None => image.retain(),
    }
}

#[derive(Default)]
pub struct Cache {
    app_icons: RefCell<HashMap<String, Option<Retained<NSImage>>>>,
    file_icons: RefCell<HashMap<String, Retained<NSImage>>>,
    thumbs: RefCell<HashMap<i64, Option<Retained<NSImage>>>>,
    previews: RefCell<HashMap<String, Option<Retained<NSImage>>>>,
}

impl Cache {
    /// Icon of an installed app, 16 points.
    pub fn app_icon(&self, bundle_id: &str) -> Option<Retained<NSImage>> {
        if bundle_id.is_empty() {
            return None;
        }
        self.app_icons
            .borrow_mut()
            .entry(bundle_id.to_string())
            .or_insert_with(|| {
                let workspace = NSWorkspace::sharedWorkspace();
                let url = workspace
                    .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?;
                let path = url.path()?;
                let icon = workspace.iconForFile(&path);
                Some(shrink(&icon, 16.0))
            })
            .clone()
    }

    /// Finder icon for a path, 40 points. Cached by extension so similar files share one entry.
    pub fn file_icon(&self, path: &str) -> Retained<NSImage> {
        let p = Path::new(path);
        let key = if p.is_dir() {
            if path.ends_with(".app") {
                path.to_string()
            } else {
                "/dir".to_string()
            }
        } else {
            p.extension()
                .map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
        };
        let mut icons = self.file_icons.borrow_mut();
        if let Some(known) = icons.get(&key) {
            return known.clone();
        }
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        let icon = shrink(&icon, 40.0);
        // A file that is gone gives a blank page, which is wrong for the others of its kind.
        if p.exists() {
            if icons.len() > 64 {
                icons.clear();
            }
            icons.insert(key, icon.clone());
        }
        icon
    }

    /// Thumbnail of an image item, loaded from disk on first use.
    pub fn thumb(&self, id: i64, path: &Path) -> Option<Retained<NSImage>> {
        let mut thumbs = self.thumbs.borrow_mut();
        if thumbs.len() > 48 {
            thumbs.clear();
        }
        thumbs
            .entry(id)
            .or_insert_with(|| {
                NSImage::initWithContentsOfFile(
                    NSImage::alloc(),
                    &NSString::from_str(&path.to_string_lossy()),
                )
            })
            .clone()
    }

    /// Quick Look's picture of a file on the shelf. The outer None means it was not asked for yet,
    /// the inner one that there is none, or none so far.
    pub fn preview(&self, path: &str) -> Option<Option<Retained<NSImage>>> {
        self.previews.borrow().get(path).cloned()
    }

    pub fn set_preview(&self, path: &str, image: Option<Retained<NSImage>>) {
        self.previews.borrow_mut().insert(path.to_string(), image);
    }

    /// Frees the decoded pictures. They load again when a card needs them.
    pub fn drop_thumbs(&self) {
        self.thumbs.borrow_mut().clear();
        self.previews.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_does_not_give_its_icon_to_others() {
        let name = format!("lite-notch-icon-{}.pdf", std::process::id());
        let real = std::env::temp_dir().join(name);
        std::fs::write(&real, "%PDF-1.4").unwrap();
        let real_path = real.to_string_lossy();
        let picture = |cache: &Cache| cache.file_icon(&real_path).TIFFRepresentation();
        let expected = picture(&Cache::default());

        let cache = Cache::default();
        cache.file_icon("/nowhere/gone.pdf");
        assert!(picture(&cache) == expected);
        std::fs::remove_file(&real).unwrap();
    }
}
