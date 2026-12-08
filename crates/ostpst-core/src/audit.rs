//! A structural audit of a Unicode PST: the things Outlook checks before it trusts a
//! file, recomputed from the file's own indexes and compared with what is on disk.
//!
//! [`crate::validate`] asks "can every folder and message be read back?". That is not
//! what makes Outlook send someone to SCANPST. Outlook allocates new space from the
//! allocation maps, so it cares whether the maps agree with the B-trees, whether every
//! map page is where it expects one and carries a good checksum, whether the header's
//! counters are past every id in use, and whether any two structures share bytes. None
//! of that is visible to a reader that only follows the index, which is why a file can
//! validate cleanly and still be refused.
//!
//! Nothing here writes. The audit reads the header, the head of every AMap section (the
//! four 512-byte slots where map pages live), every B-tree page and every block, in
//! file order, once. It never decodes a message, so its report describes structure
//! only and carries no mail content: offsets, ids, counts.
//!
//! The same audit run on a PST that Outlook itself wrote is how this project checks its
//! own assumptions. Where FMap and FPMap pages recur in files over 125 MB and 2 GB is
//! derived in [`crate::amap`] rather than observed; [`MapLayout`] records where map
//! pages actually are, and whether that matches the derivation.

use crate::amap::{
    has_fmap, has_fpmap, has_pmap, DLIST_AT, MAP_BYTES, OFF_CB_AMAP_FREE, OFF_F_AMAP_VALID,
    OFF_IB_AMAP_LAST, OFF_IB_FILE_EOL, PTYPE_AMAP, PTYPE_DLIST, PTYPE_FMAP, PTYPE_FPMAP,
    PTYPE_PMAP,
};
use crate::ndb::{crc32, Pst};
use crate::repair::{sig, AMAP_EVERY, AMAP_FIRST, MAP_SLOTS, PAGE};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

const TRAILER_AT: usize = 496;
const PTYPE_BBT: u8 = 0x80;
const PTYPE_NBT: u8 = 0x81;
/// How many examples of one kind of problem are listed; the rest are counted.
const EXAMPLES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// A structure is wrong in a way Outlook can trip over.
    Error,
    /// Not as Outlook writes it, but not known to stop Outlook.
    Warning,
    /// Recorded for comparison with files Outlook wrote.
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub severity: Severity,
    pub area: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeaderAudit {
    pub w_ver: u16,
    pub w_ver_client: u16,
    pub client_magic: String,
    pub platform_create: u8,
    pub platform_access: u8,
    pub crypt_method: u8,
    pub sentinel: u8,
    pub crc_partial_ok: bool,
    pub crc_full_ok: bool,
    pub f_amap_valid: u8,
    pub ib_file_eof: u64,
    pub actual_size: u64,
    pub ib_amap_last: u64,
    pub ib_amap_last_expected: u64,
    pub cb_amap_free: u64,
    /// Free bytes according to the AMaps on disk, within the file.
    pub cb_amap_free_on_disk: u64,
    pub cb_pmap_free: u64,
    pub bid_next_b: u64,
    pub max_block_bid: u64,
    pub bid_next_p: u64,
    pub max_page_bid: u64,
    /// NID types whose counter in `rgnid` is not past the highest index in use.
    /// Recorded only: a PST Outlook wrote shows the same, so Outlook does not rely on it.
    pub rgnid_behind: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MapPageAt {
    pub section: u64,
    pub slot: u64,
    pub offset: u64,
    pub ptype: String,
    pub checksum_ok: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DListAudit {
    pub present: bool,
    pub checksum_ok: bool,
    pub signature_ok: bool,
    pub flags: u8,
    pub entries: u8,
    pub current_page: u32,
    /// Entries naming an AMap past the end of the file.
    pub entries_out_of_range: usize,
    /// Entries whose free count differs from the AMap on disk.
    pub entries_disagreeing: usize,
}

/// Where the map pages are, against where [`crate::amap`] puts them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MapLayout {
    pub sections: u64,
    /// True when the file ends exactly on a section boundary.
    pub ends_on_section_boundary: bool,
    pub amaps_ok: u64,
    pub amaps_bad: u64,
    pub pmaps_found: u64,
    pub pmaps_expected: u64,
    /// PMaps whose bits are all 1 ("no page free"), as some writers leave them.
    pub pmaps_all_allocated: u64,
    /// PMaps whose bits are 0 exactly at the live B-tree pages, as Outlook writes them.
    pub pmaps_consistent: u64,
    /// AMap section numbers carrying an FMap page, and where the derivation expects one.
    pub fmap_sections: Vec<u64>,
    pub fmap_sections_expected: Vec<u64>,
    pub fpmap_sections: Vec<u64>,
    pub fpmap_sections_expected: Vec<u64>,
    /// Every map page found in a slot other than the derived one, or with a bad
    /// checksum, or a PMap where none is expected. Capped.
    pub unexpected: Vec<MapPageAt>,
    pub unexpected_count: usize,
    /// True when every map page is where the derivation puts it and nowhere else.
    pub placement_matches_derivation: bool,
    pub dlist: DListAudit,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Audit {
    pub path: String,
    /// False for a layout this audit does not cover (ANSI, 4K-page OST); see findings.
    pub applicable: bool,
    pub header: HeaderAudit,
    pub maps: MapLayout,
    pub nodes: u64,
    pub blocks: u64,
    pub internal_blocks: u64,
    pub btree_pages: u64,
    /// 64-byte slots in use by a block, page or map page that the AMap calls free.
    /// Outlook would hand these out again and overwrite what is there.
    pub slots_used_but_free: u64,
    /// 64-byte slots the AMap calls allocated that nothing in the index uses. Space
    /// leaked by earlier writes; Outlook's own files have some.
    pub slots_allocated_unused: u64,
    pub overlaps: u64,
    pub out_of_file: u64,
    pub misaligned: u64,
    pub block_trailer_errors: u64,
    pub block_checksum_errors: u64,
    pub page_trailer_errors: u64,
    pub dangling_references: u64,
    pub unreferenced_blocks: u64,
    pub duplicate_nids: u64,
    /// Stored cRef minus references counted from the NBT and the internal blocks, as a
    /// histogram ("-1", "0", "1", ..., "other"). Recorded, not judged: how Outlook
    /// counts is what a file it wrote shows.
    pub refcount_difference: BTreeMap<String, u64>,
    pub errors: usize,
    pub warnings: usize,
    pub findings: Vec<Finding>,
}

impl Audit {
    fn add(&mut self, severity: Severity, area: &str, message: String) {
        match severity {
            Severity::Error => self.errors += 1,
            Severity::Warning => self.warnings += 1,
            Severity::Info => {}
        }
        self.findings.push(Finding {
            severity,
            area: area.into(),
            message,
        });
    }

    /// One sentence for a report or a validation check.
    pub fn summary(&self) -> String {
        if !self.applicable {
            return "The structural audit covers Unicode 512-byte-page files only.".into();
        }
        let first = |sev: Severity| {
            self.findings
                .iter()
                .filter(|f| f.severity == sev)
                .take(3)
                .map(|f| format!("{}: {}", f.area, f.message))
                .collect::<Vec<_>>()
                .join("; ")
        };
        if self.errors > 0 {
            format!(
                "{} structural error(s). {}",
                self.errors,
                first(Severity::Error)
            )
        } else if self.warnings > 0 {
            format!(
                "No structural errors, {} warning(s). {}",
                self.warnings,
                first(Severity::Warning)
            )
        } else {
            format!(
                "Header, {} allocation map(s), {} index page(s) and {} block(s) agree with each other; no overlaps.",
                self.maps.sections, self.btree_pages, self.blocks
            )
        }
    }
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn bit(bits: &[u8], i: u64) -> bool {
    bits[(i / 8) as usize] & (0x80 >> (i % 8)) != 0
}
fn set_bit(bits: &mut [u8], i: u64) {
    bits[(i / 8) as usize] |= 0x80 >> (i % 8);
}
fn ptype_name(p: u8) -> String {
    match p {
        PTYPE_BBT => "BBT".into(),
        PTYPE_NBT => "NBT".into(),
        PTYPE_FMAP => "FMap".into(),
        PTYPE_PMAP => "PMap".into(),
        PTYPE_AMAP => "AMap".into(),
        PTYPE_FPMAP => "FPMap".into(),
        PTYPE_DLIST => "DList".into(),
        other => format!("0x{other:02X}"),
    }
}

/// A page's trailer, if it is one: (ptype, checksum good, signature, bid).
fn page_trailer(page: &[u8]) -> Option<(u8, bool, u16, u64)> {
    let ptype = page[TRAILER_AT];
    if ptype != page[TRAILER_AT + 1] || !(0x80..=0x86).contains(&ptype) {
        return None;
    }
    let crc_ok = crc32(&page[..TRAILER_AT]) == u32le(page, TRAILER_AT + 4);
    Some((
        ptype,
        crc_ok,
        u16le(page, TRAILER_AT + 2),
        u64le(page, TRAILER_AT + 8),
    ))
}

/// Something that occupies bytes in the file.
#[derive(Clone, Copy)]
struct Extent {
    at: u64,
    len: u64,
    kind: Kind,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Block { bid: u64, cb: u16 },
    BtPage,
    Map,
}

/// Audit the file at `path`. `on` is called with (done, total) and may cancel.
pub fn audit(path: &Path, on: crate::Progress) -> Result<Audit, String> {
    let path_str = path.to_string_lossy().to_string();
    let mut a = Audit {
        path: path_str.clone(),
        ..Default::default()
    };
    let mut pst = Pst::open(&path_str)?;
    if !pst.is_small_page() {
        a.add(
            Severity::Info,
            "format",
            "not a Unicode 512-byte-page file (ANSI PST or 4K-page OST); the audit does not apply"
                .into(),
        );
        return Ok(a);
    }
    a.applicable = true;
    let size = pst.actual_len;
    let h = pst.header_bytes()?;

    // ---- Header -------------------------------------------------------------------
    let hd = &mut a.header;
    hd.w_ver = u16le(&h, 10);
    hd.w_ver_client = u16le(&h, 12);
    hd.client_magic = String::from_utf8_lossy(&h[8..10]).into_owned();
    hd.platform_create = h[14];
    hd.platform_access = h[15];
    hd.crypt_method = h[513];
    hd.sentinel = h[512];
    hd.crc_partial_ok = crc32(&h[8..8 + 471]) == u32le(&h, 4);
    hd.crc_full_ok = crc32(&h[8..8 + 516]) == u32le(&h, 524);
    hd.f_amap_valid = h[OFF_F_AMAP_VALID];
    hd.ib_file_eof = u64le(&h, OFF_IB_FILE_EOL);
    hd.actual_size = size;
    hd.ib_amap_last = u64le(&h, OFF_IB_AMAP_LAST);
    hd.cb_amap_free = u64le(&h, OFF_CB_AMAP_FREE);
    hd.cb_pmap_free = u64le(&h, OFF_CB_AMAP_FREE + 8);
    hd.bid_next_p = u64le(&h, 32);
    hd.bid_next_b = u64le(&h, 516);

    if size < AMAP_FIRST + PAGE {
        a.add(
            Severity::Error,
            "header",
            "the file is too short to hold an allocation map".into(),
        );
        return Ok(a);
    }
    let sections = (size - AMAP_FIRST).div_ceil(AMAP_EVERY);
    a.header.ib_amap_last_expected = AMAP_FIRST + (sections - 1) * AMAP_EVERY;

    // ---- Indexes ------------------------------------------------------------------
    let nodes = pst.nodes();
    let blocks = pst.blocks();
    let pages = pst.page_offsets();
    a.nodes = nodes.len() as u64;
    a.blocks = blocks.len() as u64;
    a.btree_pages = pages.len() as u64;
    a.internal_blocks = blocks.iter().filter(|b| b.bid & 2 != 0).count() as u64;
    a.header.max_block_bid = blocks.iter().map(|b| b.bid & !1).max().unwrap_or(0);
    if blocks.is_empty() || pages.is_empty() {
        a.add(
            Severity::Error,
            "index",
            "the block index could not be read".into(),
        );
        return Ok(a);
    }

    let mut f = BufReader::with_capacity(1 << 20, File::open(path).map_err(|e| e.to_string())?);
    let read_at = |f: &mut BufReader<File>, at: u64, buf: &mut [u8]| -> Result<(), String> {
        let here = f.stream_position().map_err(|e| e.to_string())?;
        let delta = at as i64 - here as i64;
        if delta != 0 {
            f.seek_relative(delta).map_err(|e| e.to_string())?;
        }
        f.read_exact(buf).map_err(|e| e.to_string())
    };

    // ---- Map pages at the head of every section ----------------------------------
    let total_work = sections + pages.len() as u64 + blocks.len() as u64;
    let mut done = 0u64;
    let mut disk_amaps: Vec<Option<[u8; MAP_BYTES]>> = Vec::with_capacity(sections as usize);
    let mut disk_pmaps: HashMap<u64, [u8; MAP_BYTES]> = HashMap::new();
    let mut map_extents: Vec<Extent> = Vec::new();
    let mut head = vec![0u8; (MAP_SLOTS * PAGE) as usize];
    let layout = &mut a.maps;
    layout.sections = sections;
    layout.ends_on_section_boundary = (size - AMAP_FIRST).is_multiple_of(AMAP_EVERY);
    let mut unexpected: Vec<MapPageAt> = Vec::new();
    for i in 0..sections {
        done += 1;
        if done.is_multiple_of(256) && !on(done, total_work) {
            return Err(crate::CANCELLED.into());
        }
        let at = AMAP_FIRST + i * AMAP_EVERY;
        let avail = ((size - at) / PAGE).min(MAP_SLOTS);
        let n = (avail * PAGE) as usize;
        read_at(&mut f, at, &mut head[..n])?;
        if has_fmap(i) {
            layout.fmap_sections_expected.push(i);
        }
        if has_fpmap(i) {
            layout.fpmap_sections_expected.push(i);
        }
        if has_pmap(i) {
            layout.pmaps_expected += 1;
        }
        let mut amap = None;
        for slot in 0..avail {
            let page = &head[(slot * PAGE) as usize..((slot + 1) * PAGE) as usize];
            let Some((ptype, crc_ok, _sig, _bid)) = page_trailer(page) else {
                continue;
            };
            if ptype == PTYPE_BBT || ptype == PTYPE_NBT || ptype == PTYPE_DLIST {
                continue; // a B-tree page placed here; checked with the others
            }
            let off = at + slot * PAGE;
            map_extents.push(Extent {
                at: off,
                len: PAGE,
                kind: Kind::Map,
            });
            let expected_slot = match ptype {
                PTYPE_AMAP => slot == 0,
                PTYPE_PMAP => slot == 1 && has_pmap(i),
                PTYPE_FMAP => slot == 2 && has_fmap(i),
                PTYPE_FPMAP => slot == 3 && has_fpmap(i),
                _ => false,
            };
            match ptype {
                PTYPE_AMAP if slot == 0 && crc_ok => {
                    let mut bits = [0u8; MAP_BYTES];
                    bits.copy_from_slice(&page[..MAP_BYTES]);
                    amap = Some(bits);
                }
                PTYPE_PMAP if crc_ok => {
                    layout.pmaps_found += 1;
                    let mut bits = [0u8; MAP_BYTES];
                    bits.copy_from_slice(&page[..MAP_BYTES]);
                    if bits.iter().all(|b| *b == 0xFF) {
                        layout.pmaps_all_allocated += 1;
                    }
                    disk_pmaps.insert(i, bits);
                }
                PTYPE_FMAP => layout.fmap_sections.push(i),
                PTYPE_FPMAP => layout.fpmap_sections.push(i),
                _ => {}
            }
            if !expected_slot || !crc_ok {
                layout.unexpected_count += 1;
                if unexpected.len() < EXAMPLES * 5 {
                    unexpected.push(MapPageAt {
                        section: i,
                        slot,
                        offset: off,
                        ptype: ptype_name(ptype),
                        checksum_ok: crc_ok,
                    });
                }
            }
        }
        if amap.is_some() {
            layout.amaps_ok += 1;
        } else {
            layout.amaps_bad += 1;
        }
        disk_amaps.push(amap);
    }
    layout.unexpected = unexpected;
    layout.fmap_sections.dedup();
    layout.fpmap_sections.dedup();
    let missing_pmaps = layout.pmaps_expected.saturating_sub(layout.pmaps_found);
    layout.placement_matches_derivation = layout.unexpected_count == 0
        && missing_pmaps == 0
        && layout.fmap_sections == layout.fmap_sections_expected
        && layout.fpmap_sections == layout.fpmap_sections_expected;

    // ---- Every extent, in file order: overlaps, trailers, checksums --------------
    let mut extents: Vec<Extent> = map_extents;
    for b in &blocks {
        extents.push(Extent {
            at: b.ib,
            len: (b.cb as u64 + 16).div_ceil(64) * 64,
            kind: Kind::Block {
                bid: b.bid,
                cb: b.cb,
            },
        });
    }
    for p in &pages {
        extents.push(Extent {
            at: *p,
            len: PAGE,
            kind: Kind::BtPage,
        });
    }
    extents.sort_by_key(|e| (e.at, e.len));

    let mut used: Vec<[u8; MAP_BYTES]> = vec![[0u8; MAP_BYTES]; sections as usize];
    let mut mark = |from: u64, len: u64| {
        if from < AMAP_FIRST || len == 0 {
            return;
        }
        let end = from + len;
        let mut s = (from - AMAP_FIRST) / AMAP_EVERY;
        while s < sections {
            let start = AMAP_FIRST + s * AMAP_EVERY;
            if start >= end {
                break;
            }
            let lo = from.max(start);
            let hi = end.min(start + AMAP_EVERY);
            for slot in (lo - start) / 64..(hi - start).div_ceil(64) {
                set_bit(&mut used[s as usize], slot);
            }
            s += 1;
        }
    };

    let mut overlap_examples = Vec::new();
    let mut trailer_examples = Vec::new();
    let mut crc_examples = Vec::new();
    let mut page_examples = Vec::new();
    let mut max_end = 0u64;
    let mut max_page_bid = 0u64;
    let mut refs: HashMap<u64, u32> = HashMap::new();
    let mut buf = vec![0u8; 8192 + 64];
    for e in &extents {
        done += 1;
        if done.is_multiple_of(4096) && !on(done, total_work) {
            return Err(crate::CANCELLED.into());
        }
        if e.at < max_end {
            a.overlaps += 1;
            if overlap_examples.len() < EXAMPLES {
                overlap_examples.push(e.at);
            }
        }
        max_end = max_end.max(e.at + e.len);
        if e.at + e.len > size {
            a.out_of_file += 1;
            continue;
        }
        let align = if e.kind == Kind::BtPage { PAGE } else { 64 };
        if !e.at.is_multiple_of(align) {
            a.misaligned += 1;
        }
        mark(e.at, e.len);
        match e.kind {
            Kind::Map => {}
            Kind::BtPage => {
                let page = &mut buf[..PAGE as usize];
                read_at(&mut f, e.at, page)?;
                match page_trailer(page) {
                    Some((ptype, crc_ok, s, bid))
                        if (ptype == PTYPE_BBT || ptype == PTYPE_NBT)
                            && crc_ok
                            && s == sig(e.at, bid) =>
                    {
                        max_page_bid = max_page_bid.max(bid);
                    }
                    _ => {
                        a.page_trailer_errors += 1;
                        if page_examples.len() < EXAMPLES {
                            page_examples.push(e.at);
                        }
                    }
                }
            }
            Kind::Block { bid, cb } => {
                let len = e.len as usize;
                if len > buf.len() {
                    buf.resize(len, 0);
                }
                let data = &mut buf[..len];
                read_at(&mut f, e.at, data)?;
                let t = len - 16;
                let (t_cb, t_sig, t_crc, t_bid) = (
                    u16le(data, t),
                    u16le(data, t + 2),
                    u32le(data, t + 4),
                    u64le(data, t + 8),
                );
                if t_cb != cb || t_bid & !1 != bid & !1 || t_sig != sig(e.at, t_bid) {
                    a.block_trailer_errors += 1;
                    if trailer_examples.len() < EXAMPLES {
                        trailer_examples.push(bid);
                    }
                } else if crc32(&data[..cb as usize]) != t_crc {
                    a.block_checksum_errors += 1;
                    if crc_examples.len() < EXAMPLES {
                        crc_examples.push(bid);
                    }
                }
                // Internal blocks name other blocks: count those references.
                if bid & 2 != 0 && cb >= 8 {
                    let d = &data[..cb as usize];
                    let (btype, level, n) = (d[0], d[1], u16le(d, 2) as usize);
                    let (step, at_bid) = match (btype, level) {
                        (1, _) => (8, 0),  // XBLOCK / XXBLOCK: bids
                        (2, 0) => (24, 8), // SLBLOCK: nid, bidData, bidSub
                        (2, _) => (16, 8), // SIBLOCK: nid, bid
                        _ => (0, 0),
                    };
                    if step > 0 {
                        for k in 0..n {
                            let o = 8 + k * step + at_bid;
                            if o + 8 > d.len() {
                                break;
                            }
                            let child = u64le(d, o) & !1;
                            if child != 0 {
                                *refs.entry(child).or_default() += 1;
                            }
                            if btype == 2 && level == 0 && o + 16 <= d.len() {
                                let sub = u64le(d, o + 8) & !1;
                                if sub != 0 {
                                    *refs.entry(sub).or_default() += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    a.header.max_page_bid = max_page_bid;

    // ---- AMaps against what is in use ---------------------------------------------
    let mut free_on_disk = 0u64;
    let mut used_but_free_sections = Vec::new();
    for (s, (disk, in_use)) in disk_amaps.iter().zip(used.iter()).enumerate() {
        let Some(disk) = disk else { continue };
        let start = AMAP_FIRST + s as u64 * AMAP_EVERY;
        let in_file = ((size - start).min(AMAP_EVERY) / 64).min(MAP_BYTES as u64 * 8);
        let mut bad_here = 0u64;
        for slot in 0..in_file {
            let (d, u) = (bit(disk, slot), bit(in_use, slot));
            if !d {
                free_on_disk += 64;
            }
            if u && !d {
                bad_here += 1;
            }
            if d && !u {
                a.slots_allocated_unused += 1;
            }
        }
        if bad_here > 0 {
            a.slots_used_but_free += bad_here;
            if used_but_free_sections.len() < EXAMPLES {
                used_but_free_sections.push(s);
            }
        }
    }
    a.header.cb_amap_free_on_disk = free_on_disk;

    // PMaps as Outlook writes them (observed in a PST Outlook wrote): 0 for a page
    // holding a live B-tree page, 1 for everything else.
    for (&i, bits) in &disk_pmaps {
        let at = AMAP_FIRST + i * AMAP_EVERY;
        let mut want = [0xFFu8; MAP_BYTES];
        let lo = pages.partition_point(|p| *p < at);
        for p in pages[lo..].iter().take_while(|p| **p < at + 8 * AMAP_EVERY) {
            let b = (p - at) / PAGE;
            want[(b / 8) as usize] &= !(0x80 >> (b % 8));
        }
        if *bits == want {
            a.maps.pmaps_consistent += 1;
        }
    }

    // DList.
    let mut dl = vec![0u8; PAGE as usize];
    if DLIST_AT + PAGE <= size {
        read_at(&mut f, DLIST_AT, &mut dl)?;
        if let Some((PTYPE_DLIST, crc_ok, s, bid)) = page_trailer(&dl) {
            let d = &mut a.maps.dlist;
            d.present = true;
            d.checksum_ok = crc_ok;
            d.signature_ok = s == sig(DLIST_AT, bid);
            d.flags = dl[0];
            d.entries = dl[1];
            d.current_page = u32le(&dl, 4);
            for k in 0..(dl[1] as usize).min(476 / 4) {
                let ent = u32le(&dl, 8 + k * 4);
                let (page, free) = ((ent & 0x000F_FFFF) as usize, ent >> 20);
                match disk_amaps.get(page) {
                    None => d.entries_out_of_range += 1,
                    Some(Some(am)) => {
                        let zeros: u32 = am.iter().map(|b| b.count_zeros()).sum();
                        if zeros & 0xFFF != free {
                            d.entries_disagreeing += 1;
                        }
                    }
                    Some(None) => {}
                }
            }
            max_page_bid = max_page_bid.max(bid);
            a.header.max_page_bid = max_page_bid;
        }
    }

    // References from the node index, and the stored counts against them.
    let mut seen = HashSet::new();
    for n in &nodes {
        if !seen.insert(n.nid) {
            a.duplicate_nids += 1;
        }
        for b in [n.bid_data, n.bid_sub] {
            if b != 0 {
                *refs.entry(b & !1).or_default() += 1;
            }
        }
    }
    let known: HashMap<u64, u16> = blocks.iter().map(|b| (b.bid & !1, b.cref)).collect();
    a.dangling_references = refs.keys().filter(|b| !known.contains_key(b)).count() as u64;
    for (bid, cref) in &known {
        let counted = refs.get(bid).copied().unwrap_or(0);
        if counted == 0 {
            a.unreferenced_blocks += 1;
        }
        let diff = *cref as i64 - counted as i64;
        let key = if (-3..=3).contains(&diff) {
            diff.to_string()
        } else {
            "other".into()
        };
        *a.refcount_difference.entry(key).or_default() += 1;
    }

    // rgnid: the next index per NID type must be past every index in use.
    let mut max_index: [u32; 32] = [0; 32];
    let mut have: [bool; 32] = [false; 32];
    for n in &nodes {
        let t = (n.nid & 0x1F) as usize;
        max_index[t] = max_index[t].max(n.nid >> 5);
        have[t] = true;
    }
    for (t, (&max, &present)) in max_index.iter().zip(have.iter()).enumerate() {
        let next = u32le(&h, 44 + t * 4) >> 5;
        if present && next <= max {
            a.header.rgnid_behind.push(format!(
                "type 0x{t:02X}: next index {next}, highest in use {max}"
            ));
        }
    }

    on(total_work, total_work);
    judge(
        &mut a,
        &used_but_free_sections,
        &overlap_examples,
        &trailer_examples,
        &crc_examples,
        &page_examples,
    );
    Ok(a)
}

/// Turn the numbers into findings, worst first.
fn judge(
    a: &mut Audit,
    used_but_free_sections: &[usize],
    overlap_examples: &[u64],
    trailer_examples: &[u64],
    crc_examples: &[u64],
    page_examples: &[u64],
) {
    use Severity::*;
    let h = a.header.clone();
    let m = a.maps.clone();
    if !h.crc_partial_ok || !h.crc_full_ok {
        a.add(
            Error,
            "header",
            format!(
                "header checksum wrong (partial {}, full {})",
                if h.crc_partial_ok { "ok" } else { "bad" },
                if h.crc_full_ok { "ok" } else { "bad" }
            ),
        );
    }
    if h.sentinel != 0x80 {
        a.add(
            Error,
            "header",
            format!("bSentinel is 0x{:02X}, not 0x80", h.sentinel),
        );
    }
    if h.f_amap_valid == 0 {
        a.add(
            Error,
            "header",
            "fAMapValid is INVALID_AMAP: Outlook asks for SCANPST".into(),
        );
    } else if h.f_amap_valid != 2 {
        a.add(
            Warning,
            "header",
            format!(
                "fAMapValid is {}, Outlook 2007 SP2 and later write 2",
                h.f_amap_valid
            ),
        );
    }
    if h.ib_amap_last != h.ib_amap_last_expected {
        a.add(
            Error,
            "header",
            format!(
                "ibAMapLast is {} but the last AMap is at {}",
                h.ib_amap_last, h.ib_amap_last_expected
            ),
        );
    }
    if h.ib_file_eof != h.actual_size {
        a.add(
            Warning,
            "header",
            format!(
                "ibFileEof is {} but the file is {} bytes",
                h.ib_file_eof, h.actual_size
            ),
        );
    }
    if h.bid_next_b < h.max_block_bid {
        a.add(
            Error,
            "header",
            format!(
                "bidNextB {} is below the highest block id {}; Outlook would reuse an id",
                h.bid_next_b, h.max_block_bid
            ),
        );
    }
    if h.bid_next_p < h.max_page_bid {
        a.add(
            Error,
            "header",
            format!(
                "bidNextP {} is below the highest page id {}",
                h.bid_next_p, h.max_page_bid
            ),
        );
    }
    if !h.rgnid_behind.is_empty() {
        a.add(
            Info,
            "header",
            format!(
                "rgnid counters behind the ids in use: {}",
                h.rgnid_behind.join("; ")
            ),
        );
    }
    if h.cb_amap_free != h.cb_amap_free_on_disk {
        a.add(
            Warning,
            "header",
            format!(
                "cbAMapFree is {} but the AMaps on disk have {} free",
                h.cb_amap_free, h.cb_amap_free_on_disk
            ),
        );
    }
    if m.amaps_bad > 0 {
        a.add(
            Error,
            "maps",
            format!(
                "{} of {} AMap pages missing or failing their checksum",
                m.amaps_bad, m.sections
            ),
        );
    }
    if m.pmaps_found < m.pmaps_expected {
        a.add(
            Error,
            "maps",
            format!(
                "{} PMap pages expected, {} found",
                m.pmaps_expected, m.pmaps_found
            ),
        );
    }
    if a.slots_used_but_free > 0 {
        a.add(Error, "maps", format!(
            "{} slot(s) of 64 bytes in use but marked free in the AMap (sections {:?}); Outlook would overwrite them",
            a.slots_used_but_free, used_but_free_sections
        ));
    }
    if !m.placement_matches_derivation {
        let sev = if m.unexpected.iter().any(|u| !u.checksum_ok) {
            Error
        } else {
            Info
        };
        a.add(sev, "maps", format!(
            "map pages are not where this engine puts them: FMap in sections {:?} (derivation {:?}), FPMap in {:?} (derivation {:?}), {} unexpected page(s)",
            m.fmap_sections, m.fmap_sections_expected, m.fpmap_sections, m.fpmap_sections_expected, m.unexpected_count
        ));
    }
    if !m.dlist.present {
        a.add(Warning, "maps", "no DList page at 0x4200".into());
    } else if !m.dlist.checksum_ok {
        a.add(Error, "maps", "the DList page fails its checksum".into());
    } else if m.dlist.entries_out_of_range > 0 {
        a.add(
            Error,
            "maps",
            format!(
                "{} DList entr(ies) name an AMap past the end of the file",
                m.dlist.entries_out_of_range
            ),
        );
    }
    if a.overlaps > 0 {
        a.add(
            Error,
            "layout",
            format!(
                "{} structure(s) overlap another (offsets {:?})",
                a.overlaps, overlap_examples
            ),
        );
    }
    if a.out_of_file > 0 {
        a.add(
            Error,
            "layout",
            format!(
                "{} structure(s) run past the end of the file",
                a.out_of_file
            ),
        );
    }
    if a.misaligned > 0 {
        a.add(
            Error,
            "layout",
            format!("{} structure(s) not aligned", a.misaligned),
        );
    }
    if a.page_trailer_errors > 0 {
        a.add(
            Error,
            "index",
            format!(
                "{} B-tree page(s) with a wrong trailer, signature or checksum (offsets {:?})",
                a.page_trailer_errors, page_examples
            ),
        );
    }
    if a.block_trailer_errors > 0 {
        a.add(
            Error,
            "blocks",
            format!(
                "{} block(s) whose trailer disagrees with the index (bids {:?})",
                a.block_trailer_errors, trailer_examples
            ),
        );
    }
    if a.block_checksum_errors > 0 {
        a.add(
            Error,
            "blocks",
            format!(
                "{} block(s) failing their checksum (bids {:?})",
                a.block_checksum_errors, crc_examples
            ),
        );
    }
    if a.dangling_references > 0 {
        a.add(
            Error,
            "blocks",
            format!(
                "{} block id(s) referenced but not in the block index",
                a.dangling_references
            ),
        );
    }
    if a.duplicate_nids > 0 {
        a.add(
            Error,
            "index",
            format!("{} duplicate node id(s)", a.duplicate_nids),
        );
    }
    if a.slots_allocated_unused > 0 {
        a.add(
            Info,
            "maps",
            format!(
                "{} slot(s) of 64 bytes allocated but unused (leaked space)",
                a.slots_allocated_unused
            ),
        );
    }
    if a.unreferenced_blocks > 0 {
        a.add(
            Info,
            "blocks",
            format!("{} block(s) nothing refers to", a.unreferenced_blocks),
        );
    }
    a.add(
        Info,
        "blocks",
        format!(
            "stored cRef minus counted references: {:?}",
            a.refcount_difference
        ),
    );
    a.add(Info, "maps", format!(
        "{} PMap(s), {} all marked allocated, {} written as Outlook writes them (0 only at B-tree pages); file ends on a section boundary: {}",
        m.pmaps_found, m.pmaps_all_allocated, m.pmaps_consistent, m.ends_on_section_boundary
    ));
    a.add(
        Info,
        "header",
        format!(
            "wVer {}, wVerClient {}, client '{}', crypt {}, fAMapValid {}",
            h.w_ver, h.w_ver_client, h.client_magic, h.crypt_method, h.f_amap_valid
        ),
    );
    a.findings.sort_by_key(|f| match f.severity {
        Error => 0,
        Warning => 1,
        Info => 2,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Option<String> {
        let p = format!("../../fixtures/data/{name}");
        if std::path::Path::new(&p).exists() {
            Some(p)
        } else {
            eprintln!("skipping: run scripts/fetch-fixtures.ps1");
            None
        }
    }

    fn rebuilt_with_maps(name: &str) -> Option<std::path::PathBuf> {
        let src = fixture("dist-list.pst")?;
        let mut pst = Pst::open(&src).unwrap();
        let nodes = pst.nodes();
        let blocks = pst.blocks();
        let out = std::env::temp_dir().join(name);
        crate::repair::rebuild(
            &mut pst,
            &nodes,
            &blocks,
            out.to_str().unwrap(),
            &mut crate::silent(),
        )
        .unwrap();
        crate::amap::write_allocation_maps(&out).unwrap();
        Some(out)
    }

    #[test]
    fn a_repaired_pst_with_maps_audits_clean() {
        let Some(out) = rebuilt_with_maps("ostpst-audit-clean.pst") else {
            return;
        };
        let a = audit(&out, &mut crate::silent()).unwrap();
        assert!(a.applicable);
        assert_eq!(a.errors, 0, "{:#?}", a.findings);
        assert_eq!(a.slots_used_but_free, 0);
        assert!(a.maps.placement_matches_derivation, "{:#?}", a.maps);
        assert!(a.maps.dlist.present && a.maps.dlist.checksum_ok);
        // As observed in a PST Outlook wrote.
        assert!(a.maps.ends_on_section_boundary);
        assert_eq!(a.maps.pmaps_consistent, a.maps.pmaps_found);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn a_converted_ost_audits_clean() {
        let Some(src) = fixture("example-2013.ost") else {
            return;
        };
        let out = std::env::temp_dir().join("ostpst-audit-ost.pst");
        let mut pst = Pst::open(&src).unwrap();
        let nodes = pst.nodes();
        let blocks = pst.blocks();
        crate::repair::rebuild(
            &mut pst,
            &nodes,
            &blocks,
            out.to_str().unwrap(),
            &mut crate::silent(),
        )
        .unwrap();
        crate::amap::write_allocation_maps(&out).unwrap();
        let a = audit(&out, &mut crate::silent()).unwrap();
        assert_eq!(a.errors, 0, "{:#?}", a.findings);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn an_amap_that_frees_a_used_block_is_caught() {
        let Some(out) = rebuilt_with_maps("ostpst-audit-bad.pst") else {
            return;
        };
        // Clear the first AMap's bits after the map pages themselves and re-sign it, so
        // the page is well formed but lies about what is in use.
        let mut bytes = std::fs::read(&out).unwrap();
        let at = AMAP_FIRST as usize;
        for b in &mut bytes[at + 8..at + MAP_BYTES] {
            *b = 0;
        }
        let crc = crc32(&bytes[at..at + TRAILER_AT]);
        bytes[at + TRAILER_AT + 4..at + TRAILER_AT + 8].copy_from_slice(&crc.to_le_bytes());
        std::fs::write(&out, &bytes).unwrap();
        let a = audit(&out, &mut crate::silent()).unwrap();
        assert!(a.slots_used_but_free > 0);
        assert!(a.errors > 0);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn a_ansi_or_4k_file_is_not_applicable() {
        let Some(src) = fixture("example-2013.ost") else {
            return;
        };
        let a = audit(Path::new(&src), &mut crate::silent()).unwrap();
        assert!(!a.applicable);
    }

    /// A file past 2 GB, so the maps include FMap pages (from 32 MB) and the first
    /// FPMap (at AMap 8,192, about 2.08 GB). Writes about 2.2 GB to the temp folder, so
    /// it is ignored by default and run by CI on its own:
    /// `cargo test -p ostpst-core --release -- --ignored large_file`.
    #[test]
    #[ignore]
    fn large_file_maps_cover_fmap_and_fpmap() {
        let Some(out) = rebuilt_with_maps("ostpst-audit-large.pst") else {
            return;
        };
        let target = AMAP_FIRST + 8_200 * AMAP_EVERY + 4 * PAGE;
        let f = std::fs::OpenOptions::new().write(true).open(&out).unwrap();
        f.set_len(target).unwrap();
        drop(f);
        crate::amap::write_allocation_maps(&out).unwrap();
        let a = audit(&out, &mut crate::silent()).unwrap();
        assert_eq!(a.errors, 0, "{:#?}", a.findings);
        assert!(a.maps.fmap_sections.contains(&128) && a.maps.fmap_sections.contains(&624));
        assert_eq!(a.maps.fpmap_sections, vec![8192]);
        assert!(a.maps.placement_matches_derivation);
        // And the file still reads.
        let mut back = Pst::open(out.to_str().unwrap()).unwrap();
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        assert!(!back.nodes().is_empty());
        let _ = std::fs::remove_file(out);
    }
}
