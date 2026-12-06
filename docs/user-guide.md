# Geyn user guide

On first launch, choose **Create a tree** to name a blank tree, **Import a tree** to open an existing file, or **Try the sample** to explore the fictional Whitaker family. After opening a tree, use the tree menu to switch trees or open the sample. For setup instructions, see the [README](../README.md#run-from-source).

[Explore the tree](#explore-the-tree) · [Record people and events](#record-people-and-events) · [Review and research](#review-and-research) · [Import and share](#import-and-share) · [Storage and backups](#storage-and-backups)

## Explore the tree

- **Find person** searches names, birth names, places, years, and tags. If no results match, **Similar spellings** can suggest names with one typo. Use **Filters** to combine a place with birth or death years. The pin beside a result jumps to that person's card.
- Hover over a portrait card to see full dates, recorded places, and any distinct birth name. Cards show compact years where space allows and use the birth place when dates are missing.

### Navigate the canvas

- Follow family links between profiles. **Back** takes you to the previous profile, and **Tree** returns to the same canvas view.
- Choose **Show on tree** from a profile’s tree actions to center its card. You can also right-click a relative in **Relationships** to find that person on the canvas. Geyn opens the full tree when the person is outside the current branch or family group.
- Open **…** on a person card, or right-click it, for a **Quick summary** or to add a parent, child, or partner. Partnership links appear in the graph and in both profiles.
- Drag the canvas background or use the arrow keys to pan. Use the mouse wheel, trackpad pinch, or **+** and **−** to zoom. **Fit tree** or **Home** fits the current tree or branch. The overview map appears when part of the tree is off-screen. Click the map or drag its orange viewport frame to move around, and use the overview button to show or hide it.
- Press **Shift+arrow** to highlight the card nearest the middle of the canvas, then continue with **Shift+arrow** to move between cards. Press **Enter** to open the highlighted profile or **Shift+F10** to open its actions. **Back** from a profile returns to the same canvas position.
- Use the bookmark icon on the canvas to open **Saved views**. Save a named view of the full tree, a branch, a family group, or a relationship path. Opening it restores the canvas position and zoom. Each tree keeps its saved views in a local file beside the tree.
- Geyn remembers the last position, branch, zoom, and tag highlights for each saved tree when you switch trees or close the window. Reopening the tree returns to that canvas.
- On Windows, use **Ctrl+F** to search, **Ctrl+N** to add someone, **Alt+Left** to go back, and **Esc** to dismiss the open popup or editor. On macOS builds, use **Command** in place of **Ctrl**.
- Use **Undo** and **Redo** in the tree menu or press **Ctrl+Z** and **Ctrl+Y** on Windows. The active tree keeps up to twelve edits in its current session, including merges and bulk renames. A new edit replaces the redo history. Text fields keep their own typing history. On macOS, use **Command+Z** and **Command+Shift+Z**.

### Follow relatives and branches

- Use **Find relationship** from the tree menu or **Explore** to compare two people. Trace the parent or partner links behind the answer, browse distinct common ancestors, or restrict the search to links explicitly recorded as biological. Choose **Show path on tree** to follow the selected connection on the canvas. **Show full tree** brings the surrounding branches into view, and **Back** returns to the previous profile or canvas position.
- Choose **Show parent links** from a person card’s **…** menu to highlight their parents and see the recorded link types. Use the pin beside a parent to find their card, even when it’s outside the current branch. Press **Esc** to close the panel.
- Open **View ancestors** or **View descendants** from the **…** menu on a person card. Use the branch controls to switch direction or show more generations. **Full tree** returns to the previous canvas position and zoom.
- When a tree contains separate connected groups, open **Family groups** and search by any member's name to view their group. A person's **…** menu can also open their group directly. **Full tree** takes you back to your previous position and zoom.
- Open **Pedigree view** from a card’s **…** menu or a profile’s **Explore** tab. Follow ancestors from left to right, add missing parent links, or use the arrow on a card to make that person the focus. Shared ancestors are marked where multiple branches reach the same person.

### Organize with tags

- Open **Tags** in the tree menu or click a tag on a profile to see everyone who has it. Create a tag for several people at once, add people to an existing tag, or rename a tag across the tree. Renaming to an existing tag combines the groups. Bulk tag changes support **Undo**.
- Use **Highlight on tree** in Tags or the tag icon beside the zoom controls. Highlight people with any or all of your selected tags, and use the arrows to move between matches. The surrounding family links stay visible. Saved views remember the selected tag criteria.

## Record people and events

- Choose **My family** in the tree dropdown to create your own tree. Each profile shows the person's portrait, birth and death dates, and tags. Open **Facts** for the timeline, sources and web links, and relationships. In a narrower window, Sources and Relationships share a column beside the timeline.

### Timeline and names

- Choose **Add event** in the timeline and select a type. Record a date, place, and notes, or choose **Custom event** and give it a name. Click an event to edit it. For marriage, divorce, and related events, choose a partner to show the same event on both profiles. You can also share an existing profile-only event with a partner. Use **Filter** to narrow events by type and date range. Edit the biography and birth name below the life events.
- Adoption, christening, naturalization, graduation, cremation, wills, and several religious ceremonies have their own timeline types and transfer as standard events in GEDCOM and GEDZIP. GEDCOM imports also use the adoption record’s named parent or parents to set adoptive links. Unresolved selectors and disproven family memberships are listed in the import review. You can edit parent links in **Manage relationships**.
- Choose **Add event → Census** to record one shared household event. Enter the date and address, attach the original JPEG, PNG, or WebP scan, and record its source, reference, link, or transcription. Preview the scan while matching existing profiles or creating missing ones. Saving adds the same cited event to every matched timeline. Open it from any participant to edit it once for everyone. **Undo** reverses the save.
- Open a census citation’s scan to **Save original…** and recover the exact imported bytes. Original scans are retained in Geyn backups and GEDZIP. Plain GEDCOM exports include a census entry per participant with a Geyn marker that reconnects the entries on re-import.
- When adding a **Residence**, use **Add people** to record it on several timelines in one save. Each person gets an independently editable entry, and any existing primary residence is preserved. **Save and cite** lets you attach evidence to all the new residence entries.
- Add alternate birth, death, and burial records when dates or places conflict. Select **Compare** on an alternate record to review the dates, places, notes, and citations side by side. **Use this record** updates the preferred details and keeps both records and their citations.
- Use **Add name** under **Other names** to record maiden and married names, nicknames, aliases, and spelling variants. Attach citations to each name and find the profile by any recorded name. Alternate names and their citations travel with full GEDCOM and GEDZIP exports.
- Edit an alternate name and choose **Use as display name** to show it on the profile and tree. The previous name stays searchable under **Other names**. Both names keep their notes and citations, and **Undo** restores the previous display name.
- In the **Timeline** tab, turn on **Family events** to see dated births and deaths of parents, siblings, partners, and children alongside personal events. Use **Search events** in **Filter** to find notes, places, family names, or citation text alongside the date and type filters. The timeline shows an age or age range when the recorded dates support it. Open a family event to jump to the matching record on that person's timeline. **Back** restores your previous scroll position and filters.

### Photos and scans

- Use **Gallery** to add JPEG, PNG, or WebP photos and choose a portrait. **Timeline** gives the life events more room. **Explore** shows a checklist for missing vital information, sources, parents, and a portrait.
- Rotate a photo or source scan using the arrows in the image viewer. Geyn keeps the stored image and rotation separately, and GEDZIP exports include upright copies. Rotations support **Undo**.
- Use **Copy image** to paste the displayed portrait, photo, or scan into another app. **Save JPEG** saves a single image in its displayed orientation.
- Open a gallery photo and choose **Copy or move…** to put it in another person’s gallery with its caption, date, place, and rotation. **Undo** reverses the transfer.

### Manage relationships and profiles

- Use **Manage relationships** in a profile or the person card menu to link existing parents, children, and partners. You can change parent types and remove links. GEDCOM and GEDZIP transfer typed parent links through family memberships.
- **Relationships** shows the recorded parents siblings share. When both profiles have two explicitly biological parents, the profile and family timeline mark full siblings or half-siblings.
- To remove a profile, open **Edit profile → Remove person** and review the affected family links. Shared events and their citations stay with the surviving participants, and source records stay in the source library. Use **Undo** to restore the removed profile and its links.

### Places and maps

- In **Places**, choose **Link spelling** to assign matching events to a saved place while preserving the name written in each record. Use the pin beside an individual event to distinguish records that use the same name for different places. A saved place can have a town, parish, region, coordinates, and historical names with dates of use. **Rename place** edits the wording on unlinked events.
- Open **Event map** from a person’s **Explore** tab or **Branch event map** from the tree menu while viewing a branch. Events appear in date order, with undated events at the end. Enter latitude and longitude on a saved place to plot its events. Open an event or its citations from the list beneath the map. The offline basemap uses [Natural Earth land data](https://www.naturalearthdata.com/downloads/110m-physical-vectors/110m-land/).
- In **Places**, filter by date and sort by earliest recorded event. Open **Places** from a profile’s **Explore** tab to start with that person’s places, or choose **Visible people** when exploring a branch or group. Opening and closing an event returns you to the same place results and filters.

## Review and research

- Use **Review tree** from the tree menu or **Explore** to find conflicting dates, possible duplicates, and missing evidence. Date checks include burial or probate before death, unusually long lifespans, and dates that conflict with an explicitly biological parent link. **Open record** takes you to the event behind a finding. Dismiss findings you have checked and restore them from **Dismissed**.
- Duplicate review can match a recorded birth name or alias when the profiles also have a matching birth year or share a parent. The finding shows the name they have in common.
- After a direct record or citation fix in **Tree review**, closing the editor returns to the same review filters and page. The findings refresh after you save.
- **Review tree → Dates** flags a divorce, divorce filing, or annulment when its recorded date is clearly earlier than the couple’s first recorded marriage. Open either record from the finding.
- **Invalid calendar date** findings identify entries such as 31 April while preserving the original wording. Open the record to correct it. Timeline date filters treat these entries as undated until corrected.
- In **Review tree → Dates**, choose **Compare** when birth, death, or burial dates disagree. **Keep current** or **Use this record** moves the finding to **Dismissed**. If the dates overlap, such as a year and a day within that year, they stay available to compare on the timeline.
- Open **Compare duplicate** from the person card menu or **Explore** tab. Choose which profile to keep, then pick the preferred name, portrait, and conflicting birth, death, burial, residence, or occupation records. **Show evidence** displays citations, transcriptions, and notes. Alternate names, portraits, and timeline records stay available in the merged profile.

### Research tasks and record leads

- Add research tasks from **Explore** or open the **Research log** in the tree menu. Open a task to link people, timeline facts, and source citations under **Linked evidence**. Log each collection and date range under **Search history**, using **No result** for unsuccessful searches. When you resolve a task, use **Conclusion** to record what you found and link the evidence that supports it. Research tasks are stored in the tree and its full JSON backups.

Open **Explore → Search historical records** on a profile to choose FamilySearch or The National Archives (UK). Select a recorded name variant and check or edit the search fields before opening the archive in your browser. Paste a promising record's URL and page or entry reference into **Save a record as a lead**. Choose the profile or an existing research task as its destination.

Use **Review lead** from the profile or task to attach a JPEG, PNG, or WebP scan, enter a transcription, and select the name or timeline facts the record supports. **Cite selected facts** saves the citations with the record URL and page reference. Saved leads travel with Geyn backups.

### Sources and citations

Open a profile and use **Add source** in **Sources**. Create a source or select one already in the tree. A citation can support the overall profile, the name, or a specific timeline event. Use **Cite** on an event to attach a source to that exact entry. Event citations are also listed in **Sources**. Removing an event moves its citations to general profile evidence. Each citation keeps its own page or record reference, transcription, research note, and evidence quality. Editing a shared source updates all citations that use it. Removing a citation keeps the source available for reuse.

Click an event's citation count to read its references, transcriptions, research notes, and evidence ratings together. Edit a citation or open a source scan directly from that dialog. Closing the scan returns to the same event's citations.

Enter a **Record URL** on a citation to link directly to the record or image page. The source can still link to the collection as a whole. Open either link from the citation using the arrow button. Geyn preserves record links in full backups and in its GEDCOM and GEDZIP extensions. Printable reports with citations also link to the record.

Use **Add scans** in the **Source Library** to attach JPEG, PNG, or WebP pages to a source. You can open the pages from the library or from a citation in a profile. Full JSON backups and GEDZIP exports include the images and their captions.

In a source scan, open **Citations** to read the references, transcriptions, and research notes that use the source. Search by person, fact, or reference. Opening a citation to edit it keeps the scan viewer open behind the editor.

For a record that names multiple people, open it in **Source Library** and choose **Cite source**. Select the people it documents, then enter the page reference, transcription, or notes once. Each profile gets an independently editable citation to the same source. **Undo** reverses the batch.

GEDCOM and GEDZIP transfer source records and the citations attached to these facts. Earlier free-text source notes still appear in the profile and remain editable in **Edit profile**.

## Import and share

Use the tree menu for whole-tree transfers. For a smaller set of people, open a profile or branch before choosing an export.

### Import a tree

Open the tree name in the header to create named trees, import GEDCOM, GEDZIP, or a Geyn backup, or export the active tree. Review an import before saving it as a new tree or adding it to the current saved tree. When adding to the current tree, keep the imported people in their own group, match people already in your tree, or connect an imported parent, child, or partner. In **Match existing profiles**, choose a pair and select **Add match** to continue matching. Review all proposed changes before applying them. The full import is one undoable edit.

In **Match existing profiles**, open **Suggested matches** to compare people with a shared recorded name and matching birth information. Suggestions show the supporting details and flag multiple possible matches. Add each pair you want to include in the import review.

Geyn reads GEDCOM 5.5, 5.5.1, and 7.x in UTF-8 or BOM-marked UTF-16. The importer maps names, parent and partner links, supported life events, biographies, and source notes. Portraits can be imported from supported image files referenced by relative paths inside the GEDCOM directory. The review lists fields Geyn could not map. GEDCOM export writes version 7. Relationship events and their citations are stored as family records in GEDCOM and GEDZIP. GEDZIP packages the GEDCOM and its referenced portraits and gallery photos into one .gdz file. GEDZIP imports read the archive directly, resolve escaped file references, and report unmapped items in the review. Choose a full Geyn backup to include all saved data. Geyn preserves profile tags and web links in GEDCOM extensions.

Geyn limits GEDZIP archives to 512 MiB and 100,000 entries. The GEDCOM dataset can be up to 32 MiB, and each photo or scan can be up to 20 MiB. Choose a Geyn backup if your tree exceeds these limits.

Long imports and exports show their current stage. Choose **Cancel** or press
**Esc** during preparation to discard the operation. Geyn disables cancellation once
it starts publishing the prepared file.

The import review shows transfer counts and lists files and fields that need attention before you save. For tested coverage and known gaps by exporter, see the [GEDCOM migration compatibility report](gedcom-migration.md).

### Export a branch

Open **Explore → Export branch** to export one profile, its ancestors, its descendants, or its connected family group. The export arrow on a branch canvas can export the branch at its current generation depth. Review the included people, linked sources, and images before saving. Choose GEDZIP to include photos and scans or a Geyn backup to also include research tasks and review decisions. The **Include partners and co-parents** option adds partners of the selected people and co-parents of children already in the selection.

### Review a branch with family

Choose **Preview family review copy** from the branch export to inspect the people, timeline facts, photos, and source scans included in a read-only Geyn copy. Relatives open the `.geynreview` file from **Open family review copy** in the Tree menu. They can propose changes to a profile or timeline fact, add an explanation or scan, and return a `.geynsuggestions` file. In the original tree, open **Family suggestions** and import the returned file. Select the suggestions to approve after comparing current and proposed values. Geyn saves the approved batch as one edit that you can undo from the Tree menu. Changed or ambiguous additional and shared facts stay in the queue for review.

### Printable reports

Select **Printable reports** from the tree menu or a profile’s **Explore** tab. A pedigree chart shows up to four generations and can include portraits and citations. A family group sheet lists a person, their partners or co-parents, children, and recorded relationship events. A **Descendant register** follows up to eight generations, numbers each person once, and links parents and children within the report. Open Printable reports from a descendant branch to start with that branch’s focus and depth. Choose **Private copy** to omit photos, citations, places, and identifying details for people who may still be living.

Save the report as a standalone HTML file and open it in your browser. The **Print** button opens the browser’s print dialog, where you can choose a printer or save to PDF.

### Share a private copy

Use **Share a private copy** in the tree menu to export a GEDCOM that keeps parent and partner links. Geyn substitutes numbered placeholders for names with uncertain or recent dates. **Historical names** includes names and vital years for people with a recorded past death or a birth over 120 years ago. Review the list to hide individuals, or choose **Hide every name** to share only the connections. The copy omits photos, places, notes, sources, tags, and other events. Open a profile before sharing to limit the copy to that person and their ancestors or descendants.

## Storage and backups

Tree changes save automatically. On Windows the default folder is `%LOCALAPPDATA%\Geyn`. The personal tree uses `tree.json`, the editable sample uses `tree.sample.json`, and named trees are stored in the library. Set `GEYN_DATA_FILE` to an absolute path to use a different local location.

On Windows, Geyn stores trees, recovery points, library metadata, and saved views using authenticated AES-256-GCM. A fresh data key is generated each time a file is encrypted and Windows DPAPI protects that key for the current account. Geyn upgrades existing local files in place. Local storage on other platforms uses the existing JSON format.

To move a tree between computers, choose **Export encrypted backup** from the tree menu and save the `.geynbackup` file. On the other computer, choose **Import tree file**, open the backup, and enter the same password. Save it as a new tree after reviewing it. The backup uses Argon2id and AES-256-GCM. Keep the password so you can unlock the backup later. GEDCOM, GEDZIP, and plaintext JSON exports are also available.

Open **Settings** from the tree menu to adjust text size and motion, choose which tree and view reopen at startup, and find the local storage folder and encrypted backup controls.

Named trees are stored next to the personal tree in a separate library folder. Exports create new files. Saves detect external changes before replacing an edited tree.

Saved edits create local recovery points. Open **Recovery history** from the tree menu to inspect a point and save it under a new tree name. Geyn keeps up to eight recent points per saved tree, with a 256 MiB budget that always preserves the latest point.

## Sample portraits

The built-in imagegen tool created [the fictional Whitaker portrait atlas](../resources/whitaker-portraits.png). Geyn crops it into eight portraits in memory.

<details>
<summary>Portrait generation prompt</summary>

> Use case: photorealistic-natural. Asset type: one 4-column by 2-row edge-to-edge portrait atlas for a fictional English family in a genealogy app. Generate exactly eight distinct head-and-shoulders portraits, arranged in a precise seamless grid of 4 equal-width columns and 2 equal-height rows, each tile square, no borders or gutters. Keep each face centered within its own square, with headroom and no overlapping subjects. Top row left to right: Arthur, elderly gray-haired man in a charcoal blazer in a 1990s family photo; Evelyn, elderly woman with silver hair and a soft cardigan in a 1990s portrait; Daniel, middle-aged man with salt-and-pepper beard in a muted green shirt; Marianne, middle-aged woman with straight brown shoulder-length hair and thin glasses. Bottom row left to right: Claire, middle-aged woman with wavy ginger hair in a dark jacket; Amelia, brunette woman in her thirties with a loose bob and dark blouse; Noah, brown-haired man in his thirties with light stubble and a dark sweater; Sophie, smiling woman in her thirties with long dark red hair. Soft window light, plausible family resemblance, muted warm charcoal and olive-gray backdrops, authentic individual photography with natural skin texture. No text, numbering, watermarks, extra people, frames, or graphics. Strict 4 by 2 atlas layout across the entire image.

</details>
