//! Drawing helpers for Canvas handlers. Everything here expects a flipped view.

use std::cell::RefCell;
use std::collections::HashMap;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCompositingOperation, NSFont, NSFontAttributeName, NSFontWeightBold,
    NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName,
    NSGradient, NSGraphicsContext, NSImage, NSImageSymbolConfiguration, NSLineBreakMode,
    NSLineCapStyle, NSMutableParagraphStyle, NSParagraphStyleAttributeName,
    NSRectFillUsingOperation, NSStrikethroughStyleAttributeName, NSStringDrawing,
    NSStringDrawingDeprecated, NSStringDrawingOptions, NSTextAlignment,
};
use objc2_foundation::{
    NSAttributedStringKey, NSMutableDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgba(pub f64, pub f64, pub f64, pub f64);

impl Rgba {
    pub const WHITE: Rgba = Rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Rgba = Rgba(0.0, 0.0, 0.0, 1.0);

    pub const fn white(alpha: f64) -> Rgba {
        Rgba(1.0, 1.0, 1.0, alpha)
    }

    pub const fn black(alpha: f64) -> Rgba {
        Rgba(0.0, 0.0, 0.0, alpha)
    }

    pub fn ns(self) -> Retained<NSColor> {
        NSColor::colorWithSRGBRed_green_blue_alpha(self.0, self.1, self.2, self.3)
    }

    /// Perceived brightness in 0..1, used to pick a readable text colour.
    pub fn luma(self) -> f64 {
        0.299 * self.0 + 0.587 * self.1 + 0.114 * self.2
    }
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

pub fn inset(r: NSRect, dx: f64, dy: f64) -> NSRect {
    rect(
        r.origin.x + dx,
        r.origin.y + dy,
        r.size.width - 2.0 * dx,
        r.size.height - 2.0 * dy,
    )
}

pub fn contains(r: NSRect, p: NSPoint) -> bool {
    p.x >= r.origin.x
        && p.x < r.origin.x + r.size.width
        && p.y >= r.origin.y
        && p.y < r.origin.y + r.size.height
}

/// Whether the mouse pointer is on a screen. Its position counts from the upper edge of a pixel, so
/// on the top row it lies on the edge of the frame.
pub fn is_on_screen(screen: NSRect, pointer: NSPoint) -> bool {
    pointer.x >= screen.origin.x
        && pointer.x < screen.origin.x + screen.size.width
        && pointer.y > screen.origin.y
        && pointer.y <= screen.origin.y + screen.size.height
}

pub fn intersects(a: NSRect, b: NSRect) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}

pub fn rounded(r: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius)
}

pub fn fill_rrect(r: NSRect, radius: f64, color: Rgba) {
    color.ns().setFill();
    rounded(r, radius).fill();
}

pub fn stroke_rrect(r: NSRect, radius: f64, color: Rgba, width: f64) {
    color.ns().setStroke();
    let path = rounded(
        inset(r, width / 2.0, width / 2.0),
        (radius - width / 2.0).max(0.0),
    );
    path.setLineWidth(width);
    path.stroke();
}

pub fn fill_circle(center: NSPoint, radius: f64, color: Rgba) {
    color.ns().setFill();
    let r = rect(
        center.x - radius,
        center.y - radius,
        radius * 2.0,
        radius * 2.0,
    );
    NSBezierPath::bezierPathWithOvalInRect(r).fill();
}

/// Vertical gradient from top colour to bottom colour.
pub fn fill_gradient(r: NSRect, top: Rgba, bottom: Rgba) {
    if let Some(g) =
        NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &top.ns(), &bottom.ns())
    {
        // In a flipped view 90 degrees runs from the top edge to the bottom edge.
        g.drawInRect_angle(r, 90.0);
    }
}

/// Part of a ring, clockwise from the top.
pub fn stroke_arc(center: NSPoint, radius: f64, width: f64, fraction: f64, color: Rgba) {
    let path = NSBezierPath::bezierPath();
    // Angles run clockwise in a flipped view, and -90 degrees is the top.
    path.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle(
        center,
        radius,
        -90.0,
        -90.0 + 360.0 * fraction.clamp(0.0, 1.0),
    );
    path.setLineWidth(width);
    path.setLineCapStyle(NSLineCapStyle::Round);
    color.ns().setStroke();
    path.stroke();
}

/// Runs f with drawing clipped to a rounded rectangle.
pub fn clipped(r: NSRect, radius: f64, f: impl FnOnce()) {
    NSGraphicsContext::saveGraphicsState_class();
    rounded(r, radius).addClip();
    f();
    NSGraphicsContext::restoreGraphicsState_class();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

#[derive(Clone, Copy)]
pub struct Text {
    pub size: f64,
    pub weight: Weight,
    pub color: Rgba,
    pub mono: bool,
    /// Digits of equal width, so a changing number keeps its place.
    pub tabular: bool,
    pub center: bool,
    pub right: bool,
    pub wrap: bool,
    pub strike: bool,
}

impl Text {
    pub const fn new(size: f64, color: Rgba) -> Text {
        Text {
            size,
            weight: Weight::Regular,
            color,
            mono: false,
            tabular: false,
            center: false,
            right: false,
            wrap: false,
            strike: false,
        }
    }

    pub const fn weight(mut self, weight: Weight) -> Text {
        self.weight = weight;
        self
    }

    pub const fn mono(mut self, mono: bool) -> Text {
        self.mono = mono;
        self
    }

    pub const fn center(mut self) -> Text {
        self.center = true;
        self
    }

    pub const fn tabular(mut self) -> Text {
        self.tabular = true;
        self
    }

    pub const fn right(mut self) -> Text {
        self.right = true;
        self
    }

    /// Draws a line through the text.
    pub const fn strike(mut self) -> Text {
        self.strike = true;
        self
    }

    /// Wraps onto several lines. The rectangle height limits how many are drawn.
    pub const fn wrap(mut self) -> Text {
        self.wrap = true;
        self
    }

    pub fn font(&self) -> Retained<NSFont> {
        let weight = unsafe {
            match self.weight {
                Weight::Regular => NSFontWeightRegular,
                Weight::Medium => NSFontWeightMedium,
                Weight::Semibold => NSFontWeightSemibold,
                Weight::Bold => NSFontWeightBold,
            }
        };
        if self.mono {
            NSFont::monospacedSystemFontOfSize_weight(self.size, weight)
        } else if self.tabular {
            NSFont::monospacedDigitSystemFontOfSize_weight(self.size, weight)
        } else {
            NSFont::systemFontOfSize_weight(self.size, weight)
        }
    }

    fn attributes(&self) -> Retained<NSMutableDictionary<NSAttributedStringKey, AnyObject>> {
        let dict = NSMutableDictionary::<NSAttributedStringKey, AnyObject>::new();
        let para = NSMutableParagraphStyle::new();
        para.setLineBreakMode(if self.wrap {
            NSLineBreakMode::ByWordWrapping
        } else {
            NSLineBreakMode::ByTruncatingTail
        });
        if self.center {
            para.setAlignment(NSTextAlignment::Center);
        } else if self.right {
            para.setAlignment(NSTextAlignment::Right);
        }
        unsafe {
            dict.insert(NSFontAttributeName, &*self.font() as &AnyObject);
            dict.insert(
                NSForegroundColorAttributeName,
                &*self.color.ns() as &AnyObject,
            );
            dict.insert(NSParagraphStyleAttributeName, &*para as &AnyObject);
            if self.strike {
                dict.insert(
                    NSStrikethroughStyleAttributeName,
                    &*NSNumber::new_isize(1) as &AnyObject,
                );
            }
        }
        dict
    }

    pub fn width(&self, s: &str) -> f64 {
        let attrs = self.attributes();
        unsafe { NSString::from_str(s).sizeWithAttributes(Some(&attrs)) }
            .width
            .ceil()
    }

    pub fn draw(&self, s: &str, r: NSRect) {
        if s.is_empty() || r.size.width <= 0.0 || r.size.height <= 0.0 {
            return;
        }
        let attrs = self.attributes();
        let options = NSStringDrawingOptions::UsesLineFragmentOrigin
            | NSStringDrawingOptions::TruncatesLastVisibleLine;
        unsafe { NSString::from_str(s).drawWithRect_options_attributes(r, options, Some(&attrs)) };
    }
}

/// Symbol name, point size in tenths, and colour in bytes.
type SymbolKey = (String, u32, [u32; 4]);

thread_local! {
    static SYMBOLS: RefCell<HashMap<SymbolKey, Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

/// SF Symbol filled with one colour at the given point size. Results are cached.
pub fn symbol(name: &str, points: f64, color: Rgba) -> Option<Retained<NSImage>> {
    let key = (
        name.to_string(),
        (points * 10.0) as u32,
        [color.0, color.1, color.2, color.3].map(|c| (c * 255.0) as u32),
    );
    SYMBOLS.with(|cache| {
        cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(name),
                    None,
                )?;
                let size =
                    NSImageSymbolConfiguration::configurationWithPointSize_weight(points, unsafe {
                        NSFontWeightMedium
                    });
                let shape = base.imageWithSymbolConfiguration(&size)?;
                let extent = shape.size();
                // The symbol draws as a black stencil and the colour replaces the black, so cut-outs
                // such as the tick in a filled circle stay transparent.
                let handler = RcBlock::new(move |r: NSRect| {
                    shape.drawInRect(r);
                    color.ns().set();
                    NSRectFillUsingOperation(r, NSCompositingOperation::SourceIn);
                    Bool::YES
                });
                Some(NSImage::imageWithSize_flipped_drawingHandler(
                    extent, false, &handler,
                ))
            })
            .clone()
    })
}

/// Draws a symbol centred in r.
pub fn draw_symbol(name: &str, points: f64, color: Rgba, r: NSRect) {
    if let Some(img) = symbol(name, points, color) {
        let size = img.size();
        let dst = rect(
            r.origin.x + (r.size.width - size.width) / 2.0,
            r.origin.y + (r.size.height - size.height) / 2.0,
            size.width,
            size.height,
        );
        draw_image(&img, dst, 1.0);
    }
}

pub fn draw_image(img: &NSImage, dst: NSRect, alpha: f64) {
    unsafe {
        img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            dst,
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            alpha,
            true,
            None,
        );
    }
}

/// Scales the image to cover dst and crops the overflow.
pub fn draw_image_fill(img: &NSImage, dst: NSRect, radius: f64) {
    let size = img.size();
    if size.width <= 0.0 || size.height <= 0.0 {
        return;
    }
    let scale = (dst.size.width / size.width).max(dst.size.height / size.height);
    let (w, h) = (size.width * scale, size.height * scale);
    let target = rect(
        dst.origin.x + (dst.size.width - w) / 2.0,
        dst.origin.y + (dst.size.height - h) / 2.0,
        w,
        h,
    );
    clipped(dst, radius, || draw_image(img, target, 1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_on_the_top_row_is_on_that_screen() {
        // A display that stands above the main one.
        let (main, above) = (
            rect(0.0, 0.0, 2056.0, 1329.0),
            rect(68.0, 1329.0, 1920.0, 1080.0),
        );
        for (y, on_main, on_above) in [
            (2409.0, false, true),
            (1330.0, false, true),
            (1329.0, true, false),
            (1.0, true, false),
        ] {
            let p = NSPoint::new(994.0, y);
            let on = (is_on_screen(main, p), is_on_screen(above, p));
            assert_eq!(on, (on_main, on_above), "{y}");
        }
    }
}
