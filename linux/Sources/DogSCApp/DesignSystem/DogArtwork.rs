//! DogArtwork.swift paths and gradient stops in the original 1000-unit space.
//! Small marks use a single knockout and the enlarged, high-contrast iris.
use cairo::{Context, LinearGradient};

fn outer(cr: &Context) {
    cr.move_to(146., 246.);
    cr.curve_to(146., 163., 181., 130., 260., 130.);
    cr.line_to(477., 130.);
    cr.curve_to(718., 130., 879., 275., 879., 498.);
    cr.curve_to(879., 723., 717., 870., 477., 870.);
    cr.line_to(260., 870.);
    cr.curve_to(181., 870., 146., 837., 146., 754.);
    cr.close_path();
}
fn profile(cr: &Context) {
    cr.move_to(351., 403.);
    cr.curve_to(329., 331., 331., 277., 342., 248.);
    cr.curve_to(347., 234., 356., 230., 370., 237.);
    cr.curve_to(410., 257., 466., 313., 489., 356.);
    cr.curve_to(541., 361., 573., 378., 609., 437.);
    cr.curve_to(615., 448., 625., 454., 638., 457.);
    cr.line_to(718., 469.);
    cr.curve_to(741., 473., 749., 485., 744., 505.);
    cr.curve_to(723., 588., 672., 618., 595., 618.);
    cr.line_to(552., 618.);
    cr.curve_to(549., 675., 572., 719., 620., 750.);
    cr.curve_to(516., 796., 244., 819., 146., 742.);
    cr.curve_to(256., 708., 274., 610., 294., 536.);
    cr.curve_to(279., 552., 263., 563., 245., 569.);
    cr.curve_to(293., 509., 289., 462., 351., 403.);
    cr.close_path();
}
pub(super) fn small(cr: &Context, size: f64, iris: bool) {
    cr.scale(size / 912., size / 912.);
    cr.translate(-56., -44.);
    if iris {
        cr.arc(550., 463., 42., 0., std::f64::consts::TAU);
    } else {
        outer(cr);
        profile(cr);
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
    }
    let _ = cr.fill();
}
fn quadratic(cr: &Context, a: f64, b: f64, x: f64, y: f64) {
    let (u, v) = cr.current_point().expect("active DogArtwork subpath");
    cr.curve_to(
        (u + 2. * a) / 3.,
        (v + 2. * b) / 3.,
        (x + 2. * a) / 3.,
        (y + 2. * b) / 3.,
        x,
        y,
    );
}
fn wash(cr: &Context, colors: &[u32], from: (f64, f64), to: (f64, f64)) {
    let gradient = LinearGradient::new(from.0, from.1, to.0, to.1);
    gradient.set_extend(cairo::Extend::Pad);
    for (i, color) in colors.iter().enumerate() {
        let [_, r, g, b] = color.to_be_bytes();
        gradient.add_color_stop_rgb(
            i as f64 / (colors.len() - 1) as f64,
            r as f64 / 255.,
            g as f64 / 255.,
            b as f64 / 255.,
        );
    }
    cr.set_source(gradient).unwrap();
    cr.fill().unwrap();
}
fn illustrate(cr: &Context, detail: bool) {
    let ink = &[0x263b56, 0x0d1930, 0x050e20];
    outer(cr);
    wash(cr, ink, (328., 121.), (647., 825.));
    outer(cr);
    cr.clip();
    if detail {
        cr.move_to(407., 371.);
        quadratic(cr, 423., 312., 498., 278.);
        quadratic(cr, 517., 266., 527., 291.);
        quadratic(cr, 535., 325., 513., 385.);
        cr.close_path();
        wash(cr, &[0x9bcfff, 0x3187f5], (376., 257.), (529., 461.));
    }
    profile(cr);
    wash(cr, &[0xffffff, 0xe1f0ff], (374., 225.), (587., 687.));
    if detail {
        cr.move_to(366., 300.);
        quadratic(cr, 415., 324., 442., 361.);
        quadratic(cr, 404., 370., 379., 404.);
        quadratic(cr, 361., 357., 366., 300.);
        wash(cr, &[0xe1f0ff, 0x9bcfff], (334., 298.), (451., 409.));
        cr.move_to(709., 473.);
        cr.curve_to(692., 512., 710., 524., 742., 525.);
        cr.line_to(770., 473.);
        cr.line_to(710., 458.);
        cr.close_path();
        wash(cr, ink, (328., 121.), (647., 825.));
        cr.save().unwrap();
        profile(cr);
        cr.clip();
        cr.move_to(146., 742.);
        cr.curve_to(302., 785., 482., 704., 552., 618.);
        quadratic(cr, 548., 704., 620., 750.);
        cr.curve_to(517., 801., 243., 819., 146., 742.);
        cr.close_path();
        wash(
            cr,
            &[0x9bcfff, 0x3187f5, 0x2158aa],
            (261., 625.),
            (596., 814.),
        );
        cr.restore().unwrap();
    }
    cr.arc(
        550.,
        463.,
        if detail { 26.5 } else { 36. },
        0.,
        std::f64::consts::TAU,
    );
    cr.set_source_rgb(13. / 255., 25. / 255., 48. / 255.);
    cr.fill().unwrap();
}

/// GPUI consumes straight BGRA while Cairo ARgb32 is native-endian premultiplied.
pub(super) fn large(side: u32, detail: bool) -> image::RgbaImage {
    let mut surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, side as i32, side as i32).unwrap();
    {
        let cr = Context::new(&surface).unwrap();
        let scale = side as f64 / 1000.;
        cr.scale(scale, scale);
        illustrate(&cr, detail);
    }
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap();
    image::RgbaImage::from_fn(side, side, |x, y| {
        let off = y as usize * stride + x as usize * 4;
        let [b, g, r, a] = u32::from_ne_bytes(data[off..off + 4].try_into().unwrap()).to_le_bytes();
        let straight =
            |v: u8| ((u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a.max(1))).min(255) as u8;
        image::Rgba([straight(b), straight(g), straight(r), a])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn day_and_night_large_marks_keep_the_illustration_and_clear_margins() {
        for side in [40, 46, 92, 136, 272] {
            let frame = large(side, side != 40);
            let at = |x: u32, y: u32| frame.get_pixel(side * x / 1000, side * y / 1000).0;
            assert_eq!(at(5, 5), [0; 4]);
            let [blue, _, red, alpha] = at(250, 400);
            assert_eq!(alpha, 255);
            assert!(blue > red + 20);
            assert!(at(460, 512)[2] > 220);
            assert!(at(550, 463)[2] < 185);
            if side >= 92 {
                let [blue, _, red, a] = at(480, 720);
                assert!(blue > red + 60 && a == 255);
            }
        }
    }
}
