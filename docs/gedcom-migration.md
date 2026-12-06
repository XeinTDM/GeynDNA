# GEDCOM migration compatibility

Geyn's **Import tree file** review shows what the selected file can transfer before you save a new tree or add to the current one. The counts come from the imported tree. If you add to an existing tree, **Review changes** also shows how the selected matches or connections affect the destination.

## Import results by exporter

The four GEDCOM 5.5.1 fixtures use invented people, dates, and places. They exercise selected exporter conventions with controlled source data and locally generated images. The results describe those fixtures. Exporter versions, export settings, and the original tree can change what a GEDCOM contains.

| Exporter | Facts and notes | Relationships | Sources and citations | Media |
| --- | --- | --- | --- | --- |
| Ancestry | Birth and residence dates and places | Partner and child links, marriage date | Source title, author, publication, birth and marriage locators, both transcription blocks, confidence, and both Ancestry record IDs. Record IDs appear in the citation note. | The sampled Ancestry export contains no photo files or media links for Geyn to recover. |
| MyHeritage | Unicode names, approximate birth date, birth place, married surname as an alternate full name, and a shared note with line breaks | Partners and marriage date | Source title, marriage entry number, and citation note | The fixture's remote photo URL is shown with instructions to supply a local file. |
| RootsMagic | Repeated occupations keep their dates and distinct citations. The custom fact keeps its label, value, note, and evidence. The custom event and married name transfer. | Relationships between available people transfer. Links to missing people are identified by family record, role, and person reference. | Source title and the locator for each occupation and the custom fact | A local portrait with a Windows-style relative path and a source image transfer. The missing image appears by name. |
| Gramps | Birth date and place | Partners, marriage date, and distinct family-at-birth and adoptive links from the same family membership | Source title, birth locator, transcription, and confidence. The citation's recording date and repository need review. | A local profile image transfers. The absolute path and an attachment tied to an individual citation appear in the review. |

## Read the preview before saving

- **Ready to transfer** counts profiles, alternate names, parent and partner links, profile and family events, source records, citations, and successfully imported media. It also breaks down profile facts by type.
- **Media files needing attention** identifies missing files, unreadable images, external paths, remote URLs, broken media records, and unsupported attachment locations. A file can transfer as a profile image while its separate citation attachment needs attention.
- **Fields that will not transfer** lists GEDCOM tag paths and counts. For example, `INDI / BIRT / SOUR / DATA / DATE` is the recording date within a birth citation. Parent-link notices name profiles affected by disproven memberships or unresolved adoption selectors.
- **Family links to missing people** identifies exported references whose person records are absent. Geyn keeps the relationships between people present in the file. Cycles, self-parent links, and duplicate record IDs still prevent import.
- Plain GEDCOM media loads from JPEG, PNG, or WebP files referenced by relative paths inside the GEDCOM folder. Copy the files into that folder or a subfolder and update the `FILE` paths as needed. GEDZIP reads media from files inside the archive. Media attached directly to a profile or source can transfer. A media attachment scoped directly to a particular fact, citation, or family still needs review. For a profile portrait, the image can transfer while portrait metadata such as its title remains listed separately.

Exporter documentation describes what can be included in the exported file. [MyHeritage export and photo links](https://magazine.myheritage.com/guides-and-tips/backing-up-your-myheritage-family-tree/), [RootsMagic export options](https://help.rootsmagic.com/RM12/exporting-data.html), [Gramps GEDCOM exporter](https://github.com/gramps-project/gramps/blob/maintenance/gramps61/gramps/plugins/export/exportgedcom.py).

## Reproduce the checks

Run `cargo test --locked gedcom::migration_tests` for the four synthetic fixtures in [tests/fixtures/gedcom](../tests/fixtures/gedcom). The tests also check missing and corrupt files, paths outside the import folder, dangling links, and conflicting parent types.

The saved-tree smoke test accepts an external GEDCOM through `GEYN_VERIFY_GEDCOM`. In PowerShell, set `$env:GEYN_VERIFY_GEDCOM` to the file's absolute path and run `cargo test --locked imports_official_fixture_when_supplied_and_exchanges_saved_tree`. It saves and reloads the imported tree and checks it can be exchanged as Geyn JSON, GEDCOM, and GEDZIP. Public fixtures are linked below and are kept outside the repository.

- Ancestry 2022.08, Jefferson demo with 22 profiles. Passed the saved-tree check. [Public test export](https://github.com/neelsmith/GedCom.jl/blob/main/test/data/jeffersondemo.ged)
- RootsMagic 8, Queen genealogy sample with 4,683 profiles. Its 497 child references to absent people originally prevented import. With those references reported and skipped, it passed the saved-tree check. [Public test export](https://github.com/D-Jeffrey/gedcom-samples/blob/main/queen/Queen.ged)
- Gramps 5.1.2, Gramps' own export regression sample with 52 profiles. Passed the saved-tree check. [Public test export](https://github.com/gramps-project/gramps/blob/maintenance/gramps61/data/tests/exp_sample_ged.ged)
- MyHeritage coverage uses the synthetic fixture.
