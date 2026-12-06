use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

use zip::{CompressionMethod, ZipArchive, ZipWriter, result::ZipError, write::SimpleFileOptions};

use crate::{
    gedcom::{self, Import, MAX_FILE_BYTES, MediaUse},
    model::Family,
    photo::{MAX_INPUT_BYTES, Portrait},
    storage,
};

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 100_000;
const DATASET: &str = "gedcom.ged";

#[cfg(test)]
pub fn read(path: &Path) -> Result<Import, String> {
    read_transfer(path, None)
}

pub(crate) fn read_transfer(
    path: &Path,
    job: Option<&crate::transfer::Transfer>,
) -> Result<Import, String> {
    gedcom::transfer_phase(job, "Reading GEDZIP archive…")?;
    let source = File::open(path).map_err(|error| error.to_string())?;
    if source.metadata().map_err(|error| error.to_string())?.len() > MAX_ARCHIVE_BYTES {
        return Err("The GEDZIP exceeds the 512 MB import limit.".into());
    }
    let mut archive = ZipArchive::new(source).map_err(|error| error.to_string())?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err("The GEDZIP has too many archive entries.".into());
    }
    let text = gedcom::decode(&read_member(&mut archive, DATASET, MAX_FILE_BYTES)?)?;
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Import: open and unpack dataset");
    let mut loaded = HashMap::<(String, MediaUse), Result<Portrait, String>>::new();
    let mut photo_budget = MAX_ARCHIVE_BYTES;
    let imported = gedcom::parse_with_media_transfer(&text, job, |reference, usage| {
        let name = member_name(reference)
            .ok_or("Use a relative path to a file included in the GEDZIP archive.")?;
        loaded
            .entry((name.clone(), usage))
            .or_insert_with(|| {
                let bytes = read_member(&mut archive, &name, MAX_INPUT_BYTES.min(photo_budget))?;
                photo_budget -= bytes.len() as u64;
                match usage {
                    MediaUse::Gallery => Portrait::from_gallery_bytes(bytes),
                    MediaUse::Portrait => Portrait::from_bytes(bytes),
                    MediaUse::Scan => Portrait::from_scan_bytes(bytes),
                }
            })
            .clone()
    })?;
    if !imported.version.starts_with("7.") {
        return Err("GEDZIP requires a GEDCOM 7 dataset.".into());
    }
    Ok(imported)
}

fn member_name(reference: &str) -> Option<String> {
    if reference.is_empty() || reference.contains(['#', '?']) {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(reference)
        .decode_utf8()
        .ok()?;
    if decoded.contains(['\\', ':'])
        || decoded.chars().any(char::is_control)
        || decoded
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
        || matches!(decoded.as_ref(), DATASET | "MANIFEST.MF")
        || decoded.starts_with("META-INF/")
    {
        return None;
    }
    Some(decoded.into_owned())
}

fn read_member(archive: &mut ZipArchive<File>, name: &str, limit: u64) -> Result<Vec<u8>, String> {
    let member = archive.by_name(name).map_err(|error| match error {
        ZipError::FileNotFound => format!("The GEDZIP is missing {name}."),
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => {
            "This GEDZIP is password-protected.".into()
        }
        other => other.to_string(),
    })?;
    if !member.is_file() || member.is_symlink() || member.size() > limit {
        return Err(format!(
            "The GEDZIP member {name} has an unsupported type or size."
        ));
    }
    let mut bytes = Vec::new();
    member
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("The GEDZIP member {name} exceeds its size limit."));
    }
    Ok(bytes)
}

#[cfg(test)]
pub fn write(family: &Family, path: &Path) -> Result<(), String> {
    write_when(family, path, None, || Ok(()))
}

pub(crate) fn write_when(
    family: &Family,
    path: &Path,
    job: Option<&crate::transfer::Transfer>,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> Result<(), String> {
    storage::write_atomic_when(
        path,
        false,
        |file| {
            let mut archive = ZipWriter::new(file);
            let text = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            let media = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            archive
                .start_file(DATASET, text)
                .map_err(io::Error::other)?;
            gedcom::write_to(family, &mut archive, true)?;
            let mut written = 0;
            let total = job.map(|_| {
                family
                    .people
                    .iter()
                    .map(|person| {
                        usize::from(person.portrait.is_some()) + person.profile.photos.len()
                    })
                    .sum::<usize>()
                    + family
                        .sources
                        .iter()
                        .map(|source| source.documents.len())
                        .sum::<usize>()
            });
            let mut writing_media = || -> io::Result<()> {
                if let Some((job, total)) = job.zip(total) {
                    job.progress("Packing photos and scans…", written, total)?;
                    written += 1;
                }
                Ok(())
            };
            for person in &family.people {
                if let Some(photo) = &person.portrait {
                    writing_media()?;
                    archive
                        .start_file(gedcom::media_name(person.id), media)
                        .map_err(io::Error::other)?;
                    archive.write_all(photo.jpeg())?;
                }
            }
            for person in &family.people {
                for (index, photo) in person.profile.photos.iter().enumerate() {
                    writing_media()?;
                    archive
                        .start_file(gedcom::gallery_media_name(person.id, index), media)
                        .map_err(io::Error::other)?;
                    archive.write_all(
                        photo
                            .oriented_image()
                            .map_err(|error| io::Error::other(error.to_owned()))?
                            .jpeg(),
                    )?;
                }
            }
            for source in &family.sources {
                for (index, photo) in source.documents.iter().enumerate() {
                    writing_media()?;
                    archive
                        .start_file(gedcom::source_document_name(source.id, index, photo), media)
                        .map_err(io::Error::other)?;
                    if let Some(original) = photo.image.original() {
                        archive.write_all(original)?;
                    } else {
                        archive.write_all(
                            photo
                                .oriented_image()
                                .map_err(|error| io::Error::other(error.to_owned()))?
                                .jpeg(),
                        )?;
                    }
                }
            }
            let archive = archive.finish_into_readable().map_err(io::Error::other)?;
            let metadata = archive.metadata();
            if metadata.len() > MAX_ARCHIVE_ENTRIES {
                return Err(export_limit(
                    "This GEDZIP would contain more than 100,000 entries.",
                ));
            }
            if archive.into_inner().metadata()?.len() > MAX_ARCHIVE_BYTES {
                return Err(export_limit(
                    "This GEDZIP would exceed the 512 MiB archive limit.",
                ));
            }
            for index in 0..metadata.len() {
                let entry = metadata.entry(index).map_err(io::Error::other)?;
                if entry.name_raw() == DATASET.as_bytes() {
                    if entry.size() > MAX_FILE_BYTES {
                        return Err(export_limit("The GEDCOM dataset would exceed 32 MiB."));
                    }
                } else if entry.size() > MAX_INPUT_BYTES {
                    return Err(export_limit(
                        "A photo or scan would exceed the 20 MiB GEDZIP limit.",
                    ));
                }
            }
            Ok(())
        },
        before_commit,
    )
    .map_err(|error| error.to_string())
}

fn export_limit(message: &str) -> io::Error {
    io::Error::other(format!("{message} Choose a Geyn backup for this tree."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn oversized_dataset_is_rejected_before_export_commit() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("large.gdz");
        let mut family = Family::sample();
        family.people[0].notes = "a".repeat(MAX_FILE_BYTES as usize);

        let error = write_when(&family, &path, None, || {
            panic!("oversized archive reached commit")
        })
        .unwrap_err();

        assert!(error.contains("The GEDCOM dataset would exceed 32 MiB."));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn preserves_local_portraits_and_genealogy_in_a_zip_package() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tree.gdz");
        let family = Family::sample();
        write(&family, &path).unwrap();
        assert!(write(&family, &path).is_err());
        let mut archive = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        assert_eq!(archive.len(), 9);
        let dataset = read_member(&mut archive, DATASET, MAX_FILE_BYTES).unwrap();
        let dataset = gedcom::decode(&dataset).unwrap();
        assert!(dataset.contains("1 OBJE @M1@"));
        assert!(dataset.contains("1 FILE media/person-1.jpg\n2 FORM image/jpeg"));
        assert_eq!(
            read_member(&mut archive, "media/person-1.jpg", MAX_INPUT_BYTES).unwrap(),
            family.people[0].portrait.as_ref().unwrap().jpeg()
        );

        let imported = read(&path).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        assert_eq!(imported.family.partnerships, family.partnerships);
        for (mut expected, mut actual) in family.people.into_iter().zip(imported.family.people) {
            expected.portrait.take();
            assert!(actual.portrait.take().is_some());
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn packages_scans_as_multimedia_on_their_source() {
        use crate::{life::PhotoDetails, photo::read_images};

        let directory = tempfile::tempdir().unwrap();
        let scan = directory.path().join("Église register.png");
        image::DynamicImage::new_rgb8(283, 650).save(&scan).unwrap();
        let (mut documents, warning) =
            read_images(vec![scan, directory.path().join("missing.jpg")]);
        assert!(warning.unwrap().contains("missing"));
        assert_eq!(documents.len(), 1);
        documents[0].details = PhotoDetails {
            caption: "Baptism entries on the left page.".into(),
            place: "Bristol".into(),
            date: "circa 1914".into(),
            ..PhotoDetails::default()
        };
        let mut family = Family::sample();
        family.sources[0].documents = documents;
        let path = directory.path().join("tree.gdz");
        write(&family, &path).unwrap();

        let mut archive = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let dataset =
            gedcom::decode(&read_member(&mut archive, DATASET, MAX_FILE_BYTES).unwrap()).unwrap();
        let source = dataset.split("0 @S1@ SOUR").nth(1).unwrap();
        assert!(
            source
                .lines()
                .take_while(|line| !line.starts_with("0 "))
                .any(|line| line == "1 OBJE @D1_0@")
        );
        let member = read_member(
            &mut archive,
            "media/source-1-document-0.jpg",
            MAX_INPUT_BYTES,
        )
        .unwrap();
        assert_eq!(member, family.sources[0].documents[0].image.jpeg());

        let imported = read(&path).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let document = &imported.family.sources[0].documents[0];
        assert_eq!(document.title, "Église register");
        assert_eq!(document.image.dimensions(), (283, 650));
        assert_eq!(document.details, family.sources[0].documents[0].details);
        assert_eq!(
            imported.family.people[0].citations,
            family.people[0].citations
        );

        let plain = directory.path().join("tree.ged");
        gedcom::write(&family, &plain).unwrap();
        assert!(
            gedcom::read(&plain).unwrap().family.sources[0]
                .documents
                .is_empty()
        );
    }

    #[test]
    fn packages_rotated_photos_and_source_scans_in_the_displayed_orientation() {
        use crate::{
            life::{GalleryPhoto, PhotoDetails},
            photo::PhotoRotation,
        };
        let directory = tempfile::tempdir().unwrap();
        let scan = directory.path().join("Sideways.png");
        image::DynamicImage::new_rgb8(200, 320).save(&scan).unwrap();
        let photo = GalleryPhoto {
            scan_id: String::new(),
            title: "Register".into(),
            image: Portrait::from_gallery_file(&scan).unwrap(),
            details: PhotoDetails {
                rotation: PhotoRotation::Left,
                caption: "Archive page 28".into(),
                ..PhotoDetails::default()
            },
        };
        let mut family = Family::sample();
        family.people[0].profile.photos.push(photo.clone());
        family.sources[0].documents.push(photo.clone());
        let path = directory.path().join("tree.gdz");
        write(&family, &path).unwrap();
        let restored = read(&path).unwrap();
        assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
        for restored in [
            &restored.family.people[0].profile.photos[0],
            &restored.family.sources[0].documents[0],
        ] {
            assert_eq!(restored.oriented_image().unwrap().dimensions(), (320, 200));
            assert_eq!(restored.details.caption, photo.details.caption);
        }
        assert_eq!(
            family.sources[0].documents[0].image.dimensions(),
            (200, 320)
        );
    }

    #[test]
    fn preview_names_missing_archive_media() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tree.gdz");
        let mut archive = ZipWriter::new(File::create(&path).unwrap());
        archive
            .start_file(DATASET, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"0 HEAD\n1 GEDC\n2 VERS 7.0\n0 @I1@ INDI\n1 NAME One /Example/\n1 OBJE @M1@\n0 @M1@ OBJE\n1 FILE media/portrait.png\n0 TRLR\n").unwrap();
        archive.finish().unwrap();

        let imported = read(&path).unwrap();
        assert!(imported.family.people[0].portrait.is_none());
        assert_eq!(
            imported.review.media.get(&(
                "media/portrait.png".into(),
                "The GEDZIP is missing media/portrait.png.".into(),
            )),
            Some(&1)
        );
    }

    #[test]
    fn resolves_encoded_paths_without_extracting_entries_or_opening_remote_urls() {
        assert_eq!(
            member_name("media/%C3%89va%20Smith.jpg").as_deref(),
            Some("media/Éva Smith.jpg")
        );
        for invalid in [
            "../outside.png",
            "media/%2e%2e/outside.png",
            "https://example.com/a.jpg",
            "/etc/photo.png",
            "media%5Cphoto.png",
            "photo.png?inline",
            "photo.png#fragment",
            "META-INF/photo.png",
            "gedcom.ged",
        ] {
            assert!(member_name(invalid).is_none());
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("incomplete.gdz");
        let mut archive = ZipWriter::new(File::create(&path).unwrap());
        archive
            .start_file("other.ged", SimpleFileOptions::default())
            .unwrap();
        archive.finish().unwrap();
        assert!(read(&path).unwrap_err().contains(DATASET));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
