use std::{
    fmt,
    fs::File,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{Image, ImageFormat};
use image::{
    DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::{
    life::GalleryPhoto,
    model::{Family, PersonId},
};

pub fn read_images(paths: Vec<PathBuf>) -> (Vec<GalleryPhoto>, Option<String>) {
    read_photos(paths, Portrait::from_gallery_file)
}

pub fn read_scans(paths: Vec<PathBuf>) -> (Vec<GalleryPhoto>, Option<String>) {
    read_photos(paths, Portrait::from_scan_file)
}

fn read_photos(
    paths: Vec<PathBuf>,
    load: impl Fn(&Path) -> Result<Portrait, String>,
) -> (Vec<GalleryPhoto>, Option<String>) {
    let mut images = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let title = path
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Image")
            .to_owned();
        match load(&path) {
            Ok(image) => images.push(GalleryPhoto {
                scan_id: String::new(),
                title,
                image,
                details: Default::default(),
            }),
            Err(error) => errors.push(format!("{title} · {error}")),
        }
    }
    let notice = errors.first().map(|first| {
        if errors.len() == 1 {
            first.clone()
        } else {
            format!("{} files could not be opened. {first}", errors.len())
        }
    });
    (images, notice)
}

pub fn append_images(existing: &mut Vec<GalleryPhoto>, added: Vec<GalleryPhoto>) -> usize {
    let mut duplicates = 0;
    for photo in added {
        if existing.iter().any(|entry| entry.image == photo.image) {
            duplicates += 1;
        } else {
            existing.push(photo);
        }
    }
    duplicates
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PhotoTransfer {
    Copy,
    Move,
}

impl Family {
    pub(crate) fn transfer_gallery_photo(
        &self,
        from: PersonId,
        index: usize,
        to: PersonId,
        transfer: PhotoTransfer,
    ) -> Result<Self, &'static str> {
        if from == to {
            return Err("Choose a different profile.");
        }
        let origin = self
            .people
            .iter()
            .position(|person| person.id == from)
            .ok_or("The source profile is no longer available.")?;
        let photo = self.people[origin]
            .profile
            .photos
            .get(index)
            .ok_or("This photo is no longer available.")?;
        let destination = self
            .people
            .iter()
            .position(|person| person.id == to)
            .ok_or("The destination profile is no longer available.")?;
        let already_there = self.people[destination].profile.photos.contains(photo);
        if already_there && transfer == PhotoTransfer::Copy {
            return Err("This profile already has the photo with these details.");
        }
        let mut family = self.clone();
        if !already_there {
            family.people[destination]
                .profile
                .photos
                .push(photo.clone());
        }
        if transfer == PhotoTransfer::Move {
            family.people[origin].profile.photos.remove(index);
        }
        Ok(family)
    }
}

const PORTRAIT_SIZE: u32 = 360;
const GALLERY_SIZE: u32 = 2400;
pub(crate) const MAX_INPUT_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ENCODED_LENGTH: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoRotation {
    #[default]
    Original,
    Right,
    Half,
    Left,
}

impl PhotoRotation {
    pub fn is_original(&self) -> bool {
        *self == Self::Original
    }

    pub fn turn(self, clockwise: bool) -> Self {
        let rotations = [Self::Original, Self::Right, Self::Half, Self::Left];
        rotations[(self as usize + if clockwise { 1 } else { 3 }) % rotations.len()]
    }
}

#[derive(Clone)]
pub struct Portrait(Arc<PhotoData>);

struct PhotoData {
    image: Arc<Image>,
    rotated: [OnceLock<Result<Portrait, String>>; 3],
    original: Option<Arc<[u8]>>,
}

impl PartialEq for Portrait {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || (self.jpeg() == other.jpeg() && self.0.original == other.0.original)
    }
}

impl Eq for Portrait {}

impl Portrait {
    pub fn save_jpeg(&self, mut path: PathBuf) -> Result<PathBuf, String> {
        match path.extension() {
            None => {
                path.set_extension("jpg");
            }
            Some(ext) if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") => {}
            _ => return Err("Choose a filename ending in .jpg or .jpeg.".into()),
        }
        crate::storage::write_atomic(&path, false, |file| file.write_all(self.jpeg()))
            .map_err(|error| error.to_string())?;
        Ok(path)
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        Self::from_bytes(Self::read_file(path)?)
    }

    pub fn from_gallery_file(path: &Path) -> Result<Self, String> {
        Self::from_gallery_bytes(Self::read_file(path)?)
    }

    pub fn from_gallery_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        Self::gallery_preview(Self::decode(&bytes)?)
    }

    pub(crate) fn from_scan_file(path: &Path) -> Result<Self, String> {
        Self::from_scan_bytes(Self::read_file(path)?)
    }

    pub(crate) fn from_scan_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let preview = Self::gallery_preview(Self::decode(&bytes)?)?;
        Ok(Self::from_jpeg_with_original(
            preview.jpeg().to_vec(),
            Some(bytes.into()),
        ))
    }

    pub(crate) fn original(&self) -> Option<&[u8]> {
        self.0.original.as_deref()
    }

    pub(crate) fn original_extension(&self) -> Option<&'static str> {
        Some(match image::guess_format(self.original()?).ok()? {
            image::ImageFormat::Jpeg => "jpg",
            image::ImageFormat::Png => "png",
            image::ImageFormat::WebP => "webp",
            _ => return None,
        })
    }

    fn gallery_preview(photo: DynamicImage) -> Result<Self, String> {
        let resized = if photo.width() > GALLERY_SIZE || photo.height() > GALLERY_SIZE {
            photo.thumbnail(GALLERY_SIZE, GALLERY_SIZE)
        } else {
            photo
        }
        .into_rgb8();
        let image = Self::encode(resized, 83).map_err(|error| error.to_string())?;
        if base64::encoded_len(image.jpeg().len(), true).unwrap_or(usize::MAX) > MAX_ENCODED_LENGTH
        {
            return Err("This photo is too large to add to the gallery.".into());
        }
        Ok(image)
    }

    pub fn as_portrait(&self) -> Result<Self, String> {
        Self::from_bytes(self.jpeg().to_vec())
    }

    pub fn oriented(&self, rotation: PhotoRotation) -> Result<&Self, &str> {
        if rotation.is_original() {
            return Ok(self);
        }
        self.0.rotated[rotation as usize - 1]
            .get_or_init(|| {
                let picture = Self::decode(self.jpeg())?;
                let turned = match rotation {
                    PhotoRotation::Right => picture.rotate90(),
                    PhotoRotation::Half => picture.rotate180(),
                    PhotoRotation::Left => picture.rotate270(),
                    PhotoRotation::Original => picture,
                };
                Self::encode(turned.into_rgb8(), 83).map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(String::as_str)
    }

    fn read_file(path: &Path) -> Result<Vec<u8>, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_INPUT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(bytes)
    }

    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        Self::from_image(Self::decode(&bytes)?).map_err(|error| error.to_string())
    }

    fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
        if bytes.len() as u64 > MAX_INPUT_BYTES {
            return Err("Choose a photo under 20 MB.".into());
        }

        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|error| error.to_string())?;
        if !matches!(
            reader.format(),
            Some(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP)
        ) {
            return Err("Choose a JPEG, PNG, or WebP photo.".into());
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
        let orientation = decoder.orientation().map_err(|error| error.to_string())?;
        let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
        picture.apply_orientation(orientation);
        Ok(picture)
    }

    pub fn from_image(picture: DynamicImage) -> image::ImageResult<Self> {
        let square = picture
            .resize_to_fill(PORTRAIT_SIZE, PORTRAIT_SIZE, FilterType::Triangle)
            .into_rgb8();
        Self::encode(square, 87)
    }

    fn encode(picture: image::RgbImage, quality: u8) -> image::ImageResult<Self> {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, quality).encode(
            &picture,
            picture.width(),
            picture.height(),
            image::ExtendedColorType::Rgb8,
        )?;
        Ok(Self::from_jpeg(jpeg))
    }

    fn from_jpeg(jpeg: Vec<u8>) -> Self {
        Self::from_jpeg_with_original(jpeg, None)
    }

    fn from_jpeg_with_original(jpeg: Vec<u8>, original: Option<Arc<[u8]>>) -> Self {
        Self(Arc::new(PhotoData {
            image: Arc::new(Image::from_bytes(ImageFormat::Jpeg, jpeg)),
            rotated: std::array::from_fn(|_| OnceLock::new()),
            original,
        }))
    }

    pub(crate) fn jpeg(&self) -> &[u8] {
        &self.0.image.bytes
    }

    pub fn image(&self) -> Arc<Image> {
        Arc::clone(&self.0.image)
    }

    pub fn dimensions(&self) -> (u32, u32) {
        jpeg_dimensions(self.jpeg()).unwrap_or((1, 1))
    }
}

fn jpeg_dimensions(bytes: &[u8]) -> image::ImageResult<(u32, u32)> {
    ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg).into_dimensions()
}

pub fn sample_portraits() -> &'static [Option<Portrait>; 8] {
    static PORTRAITS: OnceLock<[Option<Portrait>; 8]> = OnceLock::new();
    PORTRAITS.get_or_init(|| {
        let atlas =
            image::load_from_memory(include_bytes!("../resources/whitaker-portraits.png")).ok();
        std::array::from_fn(|index| {
            let atlas = atlas.as_ref()?;
            let width = atlas.width() / 4;
            let height = atlas.height() / 2;
            let x = index as u32 % 4 * width;
            let y = index as u32 / 4 * height;
            Portrait::from_image(atlas.crop_imm(x, y, width, height)).ok()
        })
    })
}

impl fmt::Debug for Portrait {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Portrait")
            .field("bytes", &self.jpeg().len())
            .finish()
    }
}

impl Serialize for Portrait {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(original) = self.original() {
            #[derive(Serialize)]
            struct Scan {
                preview: String,
                original: String,
            }
            Scan {
                preview: STANDARD.encode(self.jpeg()),
                original: STANDARD.encode(original),
            }
            .serialize(serializer)
        } else {
            serializer.serialize_str(&STANDARD.encode(self.jpeg()))
        }
    }
}

impl<'de> Deserialize<'de> for Portrait {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum StoredPhoto {
            Photo(String),
            Scan { preview: String, original: String },
        }
        let (encoded, original) = match StoredPhoto::deserialize(deserializer)? {
            StoredPhoto::Photo(preview) => (preview, None),
            StoredPhoto::Scan { preview, original } => {
                if original.len() > base64::encoded_len(MAX_INPUT_BYTES as usize, true).unwrap() {
                    return Err(D::Error::custom("Saved original scan is too large."));
                }
                let bytes = STANDARD.decode(original).map_err(D::Error::custom)?;
                if bytes.len() as u64 > MAX_INPUT_BYTES
                    || !matches!(
                        image::guess_format(&bytes),
                        Ok(image::ImageFormat::Jpeg
                            | image::ImageFormat::Png
                            | image::ImageFormat::WebP)
                    )
                {
                    return Err(D::Error::custom(
                        "Saved original scan has an unsupported format or size.",
                    ));
                }
                (preview, Some(bytes.into()))
            }
        };
        if encoded.len() > MAX_ENCODED_LENGTH {
            return Err(D::Error::custom("Saved portrait is too large."));
        }
        let bytes = STANDARD.decode(&encoded).map_err(D::Error::custom)?;
        let (width, height) = jpeg_dimensions(&bytes).map_err(D::Error::custom)?;
        if !(1..=GALLERY_SIZE).contains(&width) || !(1..=GALLERY_SIZE).contains(&height) {
            return Err(D::Error::custom("Saved photo has unexpected dimensions."));
        }
        Ok(Self::from_jpeg_with_original(bytes, original))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_and_moving_gallery_photos_preserves_metadata() {
        let mut family = Family::sample();
        let photo = GalleryPhoto {
            scan_id: String::new(),
            title: "Garden photograph".into(),
            image: family.people[0].portrait.clone().unwrap(),
            details: crate::life::PhotoDetails {
                date: "1980".into(),
                place: "York, England".into(),
                caption: "Arthur in the garden".into(),
                rotation: PhotoRotation::Right,
            },
        };
        family.people[0].profile.photos.push(photo.clone());
        let copied = family
            .transfer_gallery_photo(1, 0, 2, PhotoTransfer::Copy)
            .unwrap();
        for id in [1, 2] {
            assert_eq!(
                copied.get(id).unwrap().profile.photos,
                std::slice::from_ref(&photo)
            );
        }
        assert!(
            copied
                .transfer_gallery_photo(1, 0, 2, PhotoTransfer::Copy)
                .is_err()
        );
        let moved = copied
            .transfer_gallery_photo(1, 0, 2, PhotoTransfer::Move)
            .unwrap();
        assert!(moved.get(1).unwrap().profile.photos.is_empty());
        assert_eq!(moved.get(2).unwrap().profile.photos, [photo]);
        assert!(
            family
                .transfer_gallery_photo(1, 0, 999, PhotoTransfer::Move)
                .is_err()
        );
    }

    #[test]
    fn jpeg_export_appends_the_extension_and_keeps_existing_files() {
        let directory = tempfile::tempdir().unwrap();
        let photo = Portrait::encode(image::RgbImage::new(30, 50), 83).unwrap();
        let path = photo.save_jpeg(directory.path().join("Scan")).unwrap();
        assert_eq!(path, directory.path().join("Scan.jpg"));
        assert_eq!(std::fs::read(&path).unwrap(), photo.jpeg());
        let turned = photo.oriented(PhotoRotation::Right).unwrap();
        assert!(turned.save_jpeg(path.clone()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), photo.jpeg());
        let invalid = directory.path().join("Scan.png");
        assert!(turned.save_jpeg(invalid.clone()).is_err());
        assert!(!invalid.exists());
        let path = turned
            .save_jpeg(directory.path().join("Turned.JPEG"))
            .unwrap();
        assert_eq!(image::image_dimensions(path).unwrap(), (50, 30));
    }

    #[test]
    fn rotations_use_the_original_pixels_and_round_trip_in_a_backup() {
        use crate::life::PhotoDetails;

        let image = Portrait::encode(
            image::RgbImage::from_fn(30, 50, |x, y| {
                if x < 15 && y < 25 {
                    image::Rgb([255, 0, 0])
                } else {
                    image::Rgb([20, 20, 20])
                }
            }),
            88,
        )
        .unwrap();
        let original = image.jpeg().to_vec();
        let mut photo = GalleryPhoto {
            scan_id: String::new(),
            title: "Register".into(),
            image,
            details: PhotoDetails::default(),
        };
        photo.details.rotation = photo.details.rotation.turn(true);
        assert_eq!(photo.oriented_image().unwrap().dimensions(), (50, 30));
        let rendered = Portrait::decode(photo.oriented_image().unwrap().jpeg())
            .unwrap()
            .into_rgb8();
        assert!(rendered.get_pixel(42, 6)[0] > 200);
        assert!(rendered.get_pixel(7, 6)[0] < 40);
        let json = serde_json::to_string(&photo).unwrap();
        let mut restored: GalleryPhoto = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, photo);
        assert_eq!(restored.image.jpeg(), original);
        restored.details.rotation = restored.details.rotation.turn(false);
        assert_eq!(restored.oriented_image().unwrap().jpeg(), original);
        for _ in 0..4 {
            restored.details.rotation = restored.details.rotation.turn(true);
        }
        assert_eq!(restored.oriented_image().unwrap().jpeg(), original);
    }

    #[test]
    fn imports_portrait_and_round_trips_the_saved_image() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("photo.png");
        DynamicImage::new_rgb8(200, 300).save(&path).unwrap();
        let portrait = Portrait::from_file(&path).unwrap();
        let json = serde_json::to_string(&portrait).unwrap();
        assert_eq!(serde_json::from_str::<Portrait>(&json).unwrap(), portrait);
        assert!(Portrait::from_file(&directory.path().join("missing.png")).is_err());
    }
}
