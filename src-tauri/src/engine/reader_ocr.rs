//! Which pages of an open document get OCR, and in what order.
//!
//! A page is judged when the indexer or a mounted page first extracts it
//! (`worker::ensure_search_extracted`): its text layer is unusable
//! (`ocr::needs_ocr`) and it has images. A page the OCR cache has read is
//! used at once; one it has not is queued here, and the worker reads queued
//! pages one at a time at idle priority, rendering on its own thread and
//! recognizing on the OCR thread (`ocr_thread`), so a page never waits on
//! Vision to render. Pages a mounted page asked for go first, nearest the
//! one asked for last; the rest follow in page order.
//!
//! Pure bookkeeping, so the order is tested without PDFium or Vision.

use super::ocr::{self, OcrLine};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct ReaderOcr {
    /// Every page judged to need OCR: the progress total.
    needed: BTreeSet<u32>,
    /// Of those, the pages with no reading yet.
    unread: BTreeSet<u32>,
    /// Unread pages a mounted page asked for.
    urgent: BTreeSet<u32>,
    /// The page asked for last.
    focus: Option<u32>,
    /// The page at the OCR thread.
    in_flight: Option<u32>,
    /// Pages whose text is the OCR reading's: what the reader, search and
    /// "Save with Recognized Text" use.
    readings: BTreeMap<u32, Arc<Vec<OcrLine>>>,
}

/// How far a document's OCR has got, for the reader's indicator.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OcrStatusDto {
    /// Pages that needed OCR and have been read (or could not be).
    pub done: u32,
    /// Pages found so far that need OCR.
    pub total: u32,
    /// Pages whose text now comes from OCR.
    pub pages: Vec<u32>,
}

/// Whether the text of these documents, taken together, is OCR's on some
/// pages that need it and not yet on others. Compared as they are, the same
/// page would read as changed.
pub fn half_read(docs: &[OcrStatusDto]) -> bool {
    docs.iter().any(|d| !d.pages.is_empty()) && docs.iter().any(|d| d.done < d.total)
}

impl ReaderOcr {
    /// A page that needs OCR and has a reading (`None`: Vision failed on
    /// it). A reading with no text leaves the page's own text layer.
    pub fn note_read(&mut self, page: u32, lines: Option<Vec<OcrLine>>) {
        self.needed.insert(page);
        self.unread.remove(&page);
        self.urgent.remove(&page);
        match lines.filter(|lines| !ocr::page_text(lines).trim().is_empty()) {
            Some(lines) => {
                self.readings.insert(page, Arc::new(lines));
            }
            None => {
                self.readings.remove(&page);
            }
        }
    }

    /// A page that needs OCR and has no reading yet.
    pub fn note_unread(&mut self, page: u32) {
        if self.needed.insert(page) {
            self.unread.insert(page);
        }
    }

    pub fn is_unread(&self, page: u32) -> bool {
        self.unread.contains(&page)
    }

    /// A mounted page asked for its text: read it next if it is waiting.
    /// True when it is.
    pub fn ask(&mut self, page: u32) -> bool {
        if !self.unread.contains(&page) {
            return false;
        }
        self.urgent.insert(page);
        self.focus = Some(page);
        true
    }

    /// The page to read next, unless one is at the OCR thread already.
    pub fn next(&self) -> Option<u32> {
        if self.in_flight.is_some() {
            return None;
        }
        let near = |page: &&u32| {
            let focus = self.focus.unwrap_or(0);
            (page.abs_diff(focus), **page)
        };
        self.urgent
            .iter()
            .min_by_key(near)
            .or_else(|| self.unread.iter().next())
            .copied()
    }

    pub fn start(&mut self, page: u32) {
        self.in_flight = Some(page);
    }

    /// A page came back from the OCR thread (or could not be sent).
    pub fn finish(&mut self, page: u32, lines: Option<Vec<OcrLine>>) {
        if self.in_flight == Some(page) {
            self.in_flight = None;
        }
        self.note_read(page, lines);
    }

    /// Forget the page at the OCR thread without a reading: it stays unread.
    pub fn abandon(&mut self) {
        self.in_flight = None;
    }

    pub fn reading(&self, page: u32) -> Option<Arc<Vec<OcrLine>>> {
        self.readings.get(&page).cloned()
    }

    pub fn has_readings(&self) -> bool {
        !self.readings.is_empty()
    }

    pub fn status(&self) -> OcrStatusDto {
        OcrStatusDto {
            done: (self.needed.len() - self.unread.len()) as u32,
            total: self.needed.len() as u32,
            pages: self.readings.keys().copied().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(text: &str) -> Option<Vec<OcrLine>> {
        Some(vec![OcrLine {
            text: text.into(),
            confidence: 1.0,
            bbox: [0.1, 0.1, 0.5, 0.05],
            words: Vec::new(),
        }])
    }

    #[test]
    fn unread_pages_go_in_page_order_with_asked_pages_first() {
        let mut ocr = ReaderOcr::default();
        for page in [4, 1, 9, 7] {
            ocr.note_unread(page);
        }
        assert_eq!(ocr.next(), Some(1));
        // Pages 7 and 9 are on screen; 9 was asked for last.
        assert!(ocr.ask(7) && ocr.ask(9));
        assert!(!ocr.ask(2), "not waiting");
        assert_eq!(ocr.next(), Some(9));
        ocr.start(9);
        assert_eq!(ocr.next(), None, "one at a time");
        ocr.finish(9, reading("Arthur-Merlin Games"));
        assert_eq!(ocr.next(), Some(7));
        ocr.start(7);
        ocr.finish(7, None);
        assert_eq!(ocr.next(), Some(1));
        let status = ocr.status();
        assert_eq!((status.done, status.total), (2, 4));
        assert_eq!(status.pages, [9], "a failed reading leaves the text layer");
    }

    #[test]
    fn cached_readings_count_as_done_and_blank_ones_are_not_text() {
        let mut ocr = ReaderOcr::default();
        ocr.note_read(0, reading("Recovered text"));
        ocr.note_read(1, reading("   "));
        ocr.note_unread(2);
        assert_eq!(
            ocr.status(),
            OcrStatusDto {
                done: 2,
                total: 3,
                pages: vec![0]
            }
        );
        assert!(ocr.reading(0).is_some() && ocr.reading(1).is_none());
        // Judging a read page again does not queue it.
        ocr.note_unread(0);
        assert!(!ocr.is_unread(0));
        // An abandoned page stays unread and is offered again.
        ocr.start(2);
        ocr.abandon();
        assert_eq!(ocr.next(), Some(2));
    }

    #[test]
    fn texts_are_half_read_when_only_some_of_their_pages_are_ocrs() {
        let status = |done, total, pages: &[u32]| OcrStatusDto {
            done,
            total,
            pages: pages.to_vec(),
        };
        let (none, read) = (status(0, 0, &[]), status(2, 2, &[0, 1]));
        let (unread, some) = (status(0, 2, &[]), status(1, 2, &[0]));
        assert!(half_read(&[some.clone(), some.clone()]));
        assert!(half_read(&[read.clone(), unread.clone()]));
        assert!(!half_read(&[read.clone(), read]));
        assert!(!half_read(&[unread.clone(), unread]));
        assert!(!half_read(&[none.clone(), none]));
    }
}
