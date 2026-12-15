// Rasterization and resource compilation run on the build host only.
fn windows_icon() {
    use resvg::{tiny_skia, usvg};
    use std::{fs, path::PathBuf};
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=ui/assets/sondle.svg");
    let tree = usvg::Tree::from_data(
        include_bytes!("ui/assets/sondle.svg"),
        &usvg::Options::default(),
    )
    .unwrap();
    let sizes = [16_u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for size in sizes {
        let scale = size as f32 / tree.size().width();
        let mut pix = tiny_skia::Pixmap::new(size, size).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pix.as_mut(),
        );
        // Windows icon DIB with a separate, DWORD-aligned transparency mask.
        let offset = 6 + 16 * sizes.len() + images.len();
        let stride = size.div_ceil(32) * 4;
        let len = size * (size * 4 + stride);
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((40 + len).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        for field in [40, size, 2 * size, 0x00200001, 0, len, 0, 0, 0, 0] {
            images.extend(field.to_le_bytes());
        }
        let mut mask = vec![0_u8; (size * stride) as usize];
        for y in 0..size {
            for x in 0..size {
                let pixel = pix.pixel(x, size - 1 - y).unwrap().demultiply();
                images.extend([pixel.blue(), pixel.green(), pixel.red(), pixel.alpha()]);
                if pixel.alpha() == 0 {
                    mask[(y * stride + x / 8) as usize] |= 128 >> (x % 8);
                }
            }
        }
        images.extend(mask);
    }
    ico.extend(images);
    let icon = out.join("sondle.ico");
    let script = out.join("sondle.rc");
    fs::write(&icon, ico).unwrap();
    fs::write(
        &script,
        format!(
            "1 ICON \"{}\"\n",
            icon.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    embed_resource::compile(&script, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_icon();
    }
    println!("cargo:rustc-check-cfg=cfg(studio_frontend)");
    if std::env::var_os("CARGO_FEATURE_LIVE").is_some() {
        println!("cargo:rustc-cfg=studio_frontend");
    }
    slint_build::compile("ui/studio.slint").expect("compile native Studio preview");
}
