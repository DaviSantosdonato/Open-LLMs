//! As imagens anexadas nas conversas. O app guarda uma copia reduzida na
//! pasta de dados, para a sessao continuar abrindo mesmo se o arquivo original
//! mudar de lugar, e manda ela para a IA no formato da API de chat.
use base64::Engine as _;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// O mesmo limite do motor, por mensagem.
pub const MAX: usize = 8;
/// O mesmo tamanho que o motor manda para a IA: guardar mais nao ajuda.
const MAX_PIXELS: f64 = 1024.0 * 1024.0;
const MAX_BYTES: u64 = 20 << 20;

fn dir() -> PathBuf {
    crate::model::data_dir().join("imagens")
}

/// PNG ou JPG, pelo nome do arquivo.
pub fn is_image(p: &Path) -> bool {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.as_str()))
}

/// Guarda uma copia da imagem, em pe e reduzida, e devolve o nome dela.
pub fn store(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err(format!("passa de {} MB", MAX_BYTES >> 20));
    }
    store_bytes(&std::fs::read(path).map_err(|e| e.to_string())?)
}

/// O mesmo, com o arquivo ja na memoria.
pub fn store_bytes(raw: &[u8]) -> Result<String, String> {
    let broken = |_| "a imagem está quebrada ou não é PNG nem JPG".to_string();
    let reader = ImageReader::new(std::io::Cursor::new(raw))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
        return Err("só PNG e JPG".into());
    }
    let mut dec = reader.into_decoder().map_err(broken)?;
    let turn = dec.orientation().map_err(broken)?;
    let mut img = DynamicImage::from_decoder(dec).map_err(broken)?;
    let px = img.width() as f64 * img.height() as f64;
    if px > MAX_PIXELS {
        let k = (MAX_PIXELS / px).sqrt();
        let side = |v: u32| ((v as f64 * k) as u32).max(1);
        img = img.resize_exact(
            side(img.width()),
            side(img.height()),
            image::imageops::FilterType::CatmullRom,
        );
    }
    img.apply_orientation(turn);
    let hash = Sha256::digest(raw);
    let name: String = hash[..12].iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("{name}.png");
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    DynamicImage::ImageRgba8(img.to_rgba8())
        .save(dir().join(&name))
        .map_err(|e| format!("não consegui guardar a cópia: {e}"))?;
    Ok(name)
}

/// A imagem guardada, pronta para o pedido; None se o arquivo sumiu.
pub fn data_url(name: &str) -> Option<String> {
    let b = std::fs::read(dir().join(name)).ok()?;
    let b = base64::engine::general_purpose::STANDARD.encode(b);
    Some(format!("data:image/png;base64,{b}"))
}

/// Uma versao pequena, para mostrar na conversa.
pub fn thumb(name: &str) -> Option<image::RgbaImage> {
    let img = image::open(dir().join(name)).ok()?;
    Some(img.thumbnail(480, 480).to_rgba8())
}

/// A imagem guardada, inteira.
pub fn full(name: &str) -> Option<image::RgbaImage> {
    Some(image::open(dir().join(name)).ok()?.to_rgba8())
}

pub fn copy_to(name: &str, to: &Path) -> Result<(), String> {
    std::fs::copy(dir().join(name), to)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn remove(name: &str) {
    let _ = std::fs::remove_file(dir().join(name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_reduzida_e_recusa_o_resto() {
        let tmp = std::env::temp_dir().join(format!("olm-img-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let big = image::RgbImage::from_pixel(3000, 1500, image::Rgb([255, 0, 0]));
        for ext in ["png", "JPG"] {
            let f = tmp.join(format!("grande.{ext}"));
            big.save(&f).unwrap();
            assert!(is_image(&f));
            let name = store(&f).unwrap();
            std::fs::remove_file(&f).unwrap(); // a copia nao depende do original
            let url = data_url(&name).unwrap();
            let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
            let png = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap();
            let img = image::load_from_memory(&png).unwrap().to_rgb8();
            assert!((1400..=1449).contains(&img.width()), "{}", img.width());
            assert!((700..=725).contains(&img.height()), "{}", img.height());
            assert!(img.get_pixel(50, 50)[0] > 240 && img.get_pixel(50, 50)[1] < 15);
            assert_eq!(thumb(&name).unwrap().width(), 480);
            remove(&name);
            assert!(data_url(&name).is_none());
        }
        let fake = tmp.join("falsa.png");
        std::fs::write(&fake, "isto é texto").unwrap();
        assert!(store(&fake).is_err());
        assert!(store(&tmp.join("nao-existe.png")).is_err());
        assert!(!is_image(Path::new("notas.txt")));
        let _ = std::fs::remove_dir_all(tmp);
    }
}
