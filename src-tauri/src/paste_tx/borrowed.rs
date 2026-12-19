//! The clipboard on loan for a paste: everything that is on it is kept, the
//! dictation goes on it, and a moment later the rest comes back.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use log::{info, warn};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::ProtocolObject;
use objc2::AnyThread;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSInteger, NSString};

use super::macos::write_concealed;

/// A slow app reads the clipboard long after the keys were pressed. Nobody waits for
/// this, so it can be generous.
const GIVE_BACK_AFTER: Duration = Duration::from_secs(1);

/// Everything on a clipboard: files, formatted text and pictures too. Each item has
/// its data by type, in the order it was offered in.
struct Contents(Vec<Vec<(String, Vec<u8>)>>);

impl Contents {
    fn of(pasteboard: &NSPasteboard) -> Self {
        autoreleasepool(|_| {
            let items = pasteboard.pasteboardItems();
            let data_of = |item: Retained<NSPasteboardItem>| {
                item.types()
                    .iter()
                    .filter_map(|kind| Some((kind.to_string(), item.dataForType(&kind)?.to_vec())))
                    .collect()
            };
            Self(items.iter().flatten().map(data_of).collect())
        })
    }

    fn put_on(&self, pasteboard: &NSPasteboard) -> bool {
        autoreleasepool(|_| {
            let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = self
                .0
                .iter()
                .map(|data| {
                    let item = NSPasteboardItem::init(NSPasteboardItem::alloc());
                    for (kind, data) in data {
                        item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(kind));
                    }
                    ProtocolObject::from_retained(item)
                })
                .collect();
            pasteboard.clearContents();
            items.is_empty() || pasteboard.writeObjects(&NSArray::from_retained_slice(&items))
        })
    }
}

/// What has to come back, and the clipboard's count while it is ours.
struct Loan {
    before: Contents,
    ours: NSInteger,
}

impl Loan {
    fn take(pasteboard: &NSPasteboard, text: &str) -> Result<Self, String> {
        let before = Contents::of(pasteboard);
        match write_concealed(pasteboard, text) {
            Ok(ours) => Ok(Self { before, ours }),
            Err(e) => {
                before.put_on(pasteboard);
                Err(e)
            }
        }
    }

    /// Leaves alone what was copied since.
    fn give_back(self, pasteboard: &NSPasteboard) {
        if pasteboard.changeCount() != self.ours {
            info!("Something else is on the clipboard by now, so it stays");
        } else if !self.before.put_on(pasteboard) {
            warn!("Could not put back what was on the clipboard");
        }
    }
}

/// The one loan at a time. A new one starts by giving the old one back, so it never
/// takes a dictation for what the user had copied.
static LOAN: Mutex<Option<Loan>> = Mutex::new(None);

/// Puts `text` on the clipboard for good.
pub fn take_clipboard(text: &str) -> Result<(), String> {
    *LOAN.lock().unwrap_or_else(PoisonError::into_inner) = None;
    write_concealed(&NSPasteboard::generalPasteboard(), text).map(|_| ())
}

/// Puts `text` on the clipboard, marked so that clipboard managers don't keep it.
pub fn borrow_clipboard(text: &str) -> Result<Borrowed, String> {
    let pasteboard = NSPasteboard::generalPasteboard();
    let mut loan = LOAN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(last) = loan.take() {
        last.give_back(&pasteboard);
    }
    let taken = Loan::take(&pasteboard, text)?;
    let ours = taken.ours;
    *loan = Some(taken);
    Ok(Borrowed(ours))
}

#[must_use = "what was on the clipboard has to come back"]
pub struct Borrowed(NSInteger);

impl Borrowed {
    pub fn give_back_later(self) {
        std::thread::spawn(move || {
            std::thread::sleep(GIVE_BACK_AFTER);
            let mut loan = LOAN.lock().unwrap_or_else(PoisonError::into_inner);
            if loan.as_ref().is_some_and(|loan| loan.ours == self.0) {
                if let Some(loan) = loan.take() {
                    loan.give_back(&NSPasteboard::generalPasteboard());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::msg_send;
    use objc2_app_kit::NSPasteboardTypeString;

    /// Not the user's clipboard.
    struct Own(Retained<NSPasteboard>);

    impl Own {
        fn with(items: &[&[(&str, &str)]]) -> Self {
            let own = Self(NSPasteboard::pasteboardWithUniqueName());
            let bytes = |data: &str| data.as_bytes().to_vec();
            let items = items
                .iter()
                .map(|item| {
                    item.iter()
                        .map(|(k, d)| (k.to_string(), bytes(d)))
                        .collect()
                })
                .collect();
            assert!(Contents(items).put_on(&own.0));
            own
        }

        fn text(&self) -> Option<String> {
            // SAFETY: NSPasteboardTypeString is a read-only framework static.
            let kind = unsafe { NSPasteboardTypeString };
            self.0.stringForType(kind).map(|text| text.to_string())
        }

        fn data(&self, item: usize, kind: &str) -> Option<String> {
            let contents = Contents::of(&self.0).0;
            let (_, data) = contents.get(item)?.iter().find(|(k, _)| k == kind)?;
            String::from_utf8(data.clone()).ok()
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            // SAFETY: the pasteboard was made here, and nothing else uses it.
            let () = unsafe { msg_send![&*self.0, releaseGlobally] };
        }
    }

    const FILE: &str = "public.file-url";
    const RICH: &str = "public.rtf";
    const PLAIN: &str = "public.utf8-plain-text";

    #[test]
    fn files_and_formatted_text_come_back() {
        let own = Own::with(&[
            &[(FILE, "file:///tmp/one.txt"), (PLAIN, "one.txt")],
            &[(FILE, "file:///tmp/two.txt")],
            &[(RICH, "{\\rtf1 bold}"), (PLAIN, "bold")],
        ]);
        let loan = Loan::take(&own.0, "dictated").unwrap();
        assert_eq!(own.text().as_deref(), Some("dictated"));
        assert_eq!(own.data(0, FILE), None);

        loan.give_back(&own.0);
        assert_eq!(own.data(0, FILE).as_deref(), Some("file:///tmp/one.txt"));
        assert_eq!(own.data(0, PLAIN).as_deref(), Some("one.txt"));
        assert_eq!(own.data(1, FILE).as_deref(), Some("file:///tmp/two.txt"));
        assert_eq!(own.data(2, RICH).as_deref(), Some("{\\rtf1 bold}"));
    }

    #[test]
    fn what_was_copied_meanwhile_stays() {
        let own = Own::with(&[&[(PLAIN, "old")]]);
        let loan = Loan::take(&own.0, "dictated").unwrap();
        assert!(Contents(vec![vec![(PLAIN.into(), b"new".to_vec())]]).put_on(&own.0));
        loan.give_back(&own.0);
        assert_eq!(own.text().as_deref(), Some("new"));
    }

    #[test]
    fn an_empty_clipboard_is_empty_again() {
        let own = Own::with(&[]);
        Loan::take(&own.0, "dictated").unwrap().give_back(&own.0);
        assert_eq!(own.text(), None);
    }
}
