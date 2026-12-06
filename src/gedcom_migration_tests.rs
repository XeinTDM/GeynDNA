use std::fs;

use super::*;

fn fixture(text: &str, media: &[&str]) -> Import {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tree.ged");
    fs::write(&path, text).unwrap();
    for file in media {
        let path = directory.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbImage::from_pixel(32, 24, image::Rgb([80, 120, 160]))
            .save(path)
            .unwrap();
    }
    read(&path).unwrap()
}

#[test]
fn ancestry_keeps_citation_locators_transcripts_and_record_ids() {
    let imported = fixture(include_str!("../tests/fixtures/gedcom/ancestry.ged"), &[]);
    let family = &imported.family;
    assert_eq!(imported.review.exporter, "Ancestry.com Family Trees");
    assert_eq!(family.people.len(), 3);
    assert_eq!(family.partnerships, [[1, 2]]);
    assert_eq!(family.get(3).unwrap().parents, [1, 2]);
    assert_eq!(family.sources[0].author, "Municipal archives");
    let person = family.get(1).unwrap();
    assert_eq!(person.born, "12 MAR 1872");
    assert_eq!(person.place, "Bayport");
    assert_eq!(person.details.residence, "Quarry Bay");
    let citation = &person.citations[0];
    assert_eq!(citation.scope, CitationScope::Birth);
    assert_eq!(citation.locator, "District 4, entry 19");
    assert_eq!(citation.transcription, "Entry 19\n\nWitness: Ada Alder");
    assert_eq!(citation.quality, Some(3));
    assert_eq!(
        citation.note,
        "Ancestry record ID 1,1234::19\n\nAncestry record ID 1,5678::42"
    );
    assert_eq!(
        family.relationship_events[0].event.citations[0].locator,
        "page 81"
    );
    assert!(imported.review.fields.is_empty());
    assert!(imported.review.media.is_empty());
}

#[test]
fn myheritage_keeps_married_name_and_reports_remote_photo() {
    let imported = fixture(include_str!("../tests/fixtures/gedcom/myheritage.ged"), &[]);
    let family = &imported.family;
    assert_eq!(imported.review.exporter, "MyHeritage Family Tree Builder");
    let person = family.get(1).unwrap();
    assert_eq!(person.name, "Éva Fern");
    assert_eq!(person.born, "ABT 1888");
    assert_eq!(person.notes, "First line.\nSecond line.");
    let alternate = &person.profile.alternate_names[0];
    assert_eq!(
        (alternate.name.as_str(), alternate.kind),
        ("Éva Reed", NameKind::Married)
    );
    assert!(!imported.warnings.contains_key("_MARNM"));
    assert_eq!(family.partnerships, [[1, 2]]);
    assert_eq!(
        family.relationship_events[0].event.citations[0].note,
        "Registration copy"
    );
    assert!(person.portrait.is_none());
    assert!(
        imported
            .review
            .media
            .iter()
            .any(|((file, reason), &count)| {
                file == "https://media.example.invalid/fern.jpg"
                    && reason.contains("remote")
                    && count == 1
            })
    );
}

#[test]
fn rootsmagic_keeps_repeated_occupation_custom_fact_and_local_media() {
    let imported = fixture(
        include_str!("../tests/fixtures/gedcom/rootsmagic.ged"),
        &["media/portrait.png", "media/register.png"],
    );
    let family = &imported.family;
    assert_eq!(imported.review.exporter, "RootsMagic");
    let person = family.get(1).unwrap();
    assert_eq!(person.parents, [2]);
    assert!(family.partnerships.is_empty());
    assert_eq!(
        imported.review.missing_people,
        BTreeSet::from([
            "Family @F1@ · HUSB · @MISSING_PARENT@".into(),
            "Family @F1@ · CHIL · @MISSING_CHILD@".into(),
        ])
    );
    assert_eq!(person.details.occupation, "Weaver");
    assert_eq!(person.citations[0].locator, "Roll 12");
    assert_eq!(person.profile.alternate_names[0].name, "Ana Clay");
    let second_occupation = person
        .profile
        .events
        .iter()
        .find(|event| event.title == "Teacher")
        .unwrap();
    assert_eq!(second_occupation.date, "1903");
    assert_eq!(second_occupation.citations[0].locator, "Roll 13");
    let fact = person
        .profile
        .events
        .iter()
        .find(|event| event.title == "Time in service")
        .unwrap();
    assert_eq!(fact.kind, EventKind::Custom);
    assert_eq!(fact.note, "12 years\n\nCounted from the apprenticeship.");
    assert_eq!(fact.citations[0].locator, "Roll 14");
    assert!(
        person
            .profile
            .events
            .iter()
            .any(|event| event.title == "Apprenticeship")
    );
    assert!(person.portrait.is_some());
    assert_eq!(family.sources[0].documents[0].title, "Register");
    assert_eq!(imported.review.media.len(), 1);
    assert!(
        imported
            .review
            .media
            .keys()
            .any(|(file, reason)| { file == "media/missing.png" && reason.contains("missing") })
    );
    assert_eq!(imported.review.fields["INDI / OBJE / _PHOTO_RIN"], 1);
}

#[test]
fn gramps_keeps_role_specific_parent_types_and_reports_partial_citation_media() {
    let imported = fixture(
        include_str!("../tests/fixtures/gedcom/gramps.ged"),
        &["media/ledger.png"],
    );
    let family = &imported.family;
    assert_eq!(imported.review.exporter, "Gramps");
    assert_eq!(family.partnerships, [[1, 2]]);
    assert_eq!(family.relationship_events[0].event.date, "1888");
    let person = family.get(3).unwrap();
    assert_eq!(person.parents, [1, 2]);
    assert_eq!(person.parent_kind(1), ParentKind::BirthFamily);
    assert_eq!(person.parent_kind(2), ParentKind::Adoptive);
    assert_eq!(person.citations[0].transcription, "Birth entry transcript.");
    assert_eq!(person.citations[0].quality, Some(2));
    assert_eq!(
        imported.review.fields["INDI / BIRT / SOUR / DATA / DATE"],
        1
    );
    assert_eq!(imported.review.fields["SOUR / REPO"], 1);
    assert!(!imported.warnings.contains_key("_FREL"));
    assert!(!imported.warnings.contains_key("_MREL"));
    assert!(person.portrait.is_some());
    assert!(imported.review.media.keys().any(|(file, reason)| {
        file == "/original-computer/photos/portrait.png" && reason.contains("relative")
    }));
    assert!(imported.review.media.keys().any(|(file, reason)| {
        file == "media/ledger.png" && reason.contains("INDI / BIRT / SOUR")
    }));
}

#[test]
fn media_review_identifies_broken_links_and_files_without_loading_outside_tree() {
    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("tree");
    fs::create_dir(&folder).unwrap();
    fs::write(directory.path().join("outside.png"), b"outside").unwrap();
    fs::write(folder.join("corrupt.png"), b"not an image").unwrap();
    let imported = parse(
        "0 HEAD\n1 GEDC\n2 VERS 5.5.1\n0 @I1@ INDI\n1 NAME One /Example/\n1 OBJE @MISSING@\n1 OBJE\n2 FILE ../outside.png\n1 OBJE\n2 FILE corrupt.png\n0 TRLR\n",
        Some(folder.canonicalize().unwrap().as_path()),
    )
    .unwrap();
    for (reference, problem) in [
        ("@MISSING@", "No file reference"),
        ("../outside.png", "GEDCOM folder"),
        ("corrupt.png", "JPEG, PNG, or WebP"),
    ] {
        assert!(
            imported
                .review
                .media
                .keys()
                .any(|(file, reason)| { file == reference && reason.contains(problem) }),
            "{reference}: {:?}",
            imported.review.media
        );
    }
    assert!(imported.family.people[0].portrait.is_none());
}

#[test]
fn unknown_or_conflicting_vendor_parent_types_stay_visible() {
    let original = include_str!("../tests/fixtures/gedcom/gramps.ged");
    let text = original
        .replace(
            "2 _FREL birth\n2 _MREL Adopted",
            "2 PEDI birth\n2 _FREL Unknown\n2 _MREL Adopted",
        )
        .replace(
            "2 _FREL birth\r\n2 _MREL Adopted",
            "2 PEDI birth\n2 _FREL Unknown\n2 _MREL Adopted",
        );
    let imported = fixture(&text, &[]);
    let child = imported.family.get(3).unwrap();
    assert_eq!(child.parent_kind(1), ParentKind::BirthFamily);
    assert_eq!(child.parent_kind(2), ParentKind::BirthFamily);
    assert_eq!(imported.review.fields["INDI / FAMC / _FREL"], 1);
    assert_eq!(imported.review.fields["INDI / FAMC / _MREL"], 1);
}

#[test]
fn dangling_note_and_source_pointers_remain_in_import_review() {
    let imported = fixture(
        "0 HEAD\n1 GEDC\n2 VERS 5.5.1\n0 @I1@ INDI\n1 NAME One /Example/\n1 NOTE @MISSING@\n1 SOUR @MISSING@\n0 TRLR\n",
        &[],
    );
    assert!(imported.family.people[0].notes.is_empty());
    assert_eq!(imported.review.fields["INDI / NOTE"], 1);
    assert_eq!(imported.review.fields["INDI / SOUR"], 1);
}
