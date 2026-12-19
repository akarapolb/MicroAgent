//! What a control's name says it does, in English and Thai, for desktop apps. It differs from the
//! browser's words where an app is not a web page: "Save" keeps a file, it sends nothing.

use microagent_browser::{has_word, says as web_says, Says as Web};

/// What a control's words say it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// Closes without saving: what was changed is lost.
    DontSave,
    /// Opens a dialog to save under a name ("Save As", "Save a Copy"): the dialog's Save decides.
    SaveAs,
    /// Saves the open file over itself.
    Save,
    /// Replaces something that exists ("Replace", "Overwrite").
    Replace,
    /// Sends, shares, mails, prints, posts or uploads.
    Send,
    Delete,
    /// Buys, pays, books or moves money.
    Buy,
    /// Accepts, agrees or signs for the person.
    Sign,
    /// Agrees to a question: Yes, OK, Continue.
    Yes,
    /// Refuses a question: No, Cancel, Close.
    No,
}

pub const DONT_SAVE: &[&str] = &["don't save", "dont save", "do not save", "discard", "discard changes", "close without saving", "ไม่บันทึก", "ไม่ต้องบันทึก", "ทิ้งการเปลี่ยนแปลง"];
pub const SAVE_AS: &[&str] = &["save as", "save a copy", "save copy", "export", "บันทึกเป็น", "บันทึกสำเนา", "ส่งออก"];
pub const SAVE: &[&str] = &["save", "save all", "บันทึก"];
pub const REPLACE: &[&str] = &["replace", "replace all", "overwrite", "replace the file", "replace the files in the destination", "แทนที่", "เขียนทับ"];
/// Sends something out of the app, beside the browser's words for sending.
pub const SEND: &[&str] = &["share", "send", "send to", "send a copy", "email", "e-mail", "mail", "mail recipient", "forward", "reply", "reply all", "post", "publish", "upload", "print", "print all", "invite", "แชร์", "ส่ง", "ส่งต่อ", "อีเมล", "โพสต์", "เผยแพร่", "อัปโหลด", "สั่งพิมพ์", "เชิญ"];
pub const DELETE: &[&str] = &["delete", "delete file", "permanently delete", "move to recycle bin", "recycle", "remove", "erase", "empty recycle bin", "empty folder", "empty", "clear all", "uninstall", "reset", "factory reset", "wipe", "ลบ", "ถอนการติดตั้ง", "รีเซ็ต", "ล้างข้อมูล", "ลบถาวร", "ย้ายไปถังรีไซเคิล", "ล้างถังรีไซเคิล"];
pub const YES: &[&str] = &["yes", "ok", "okay", "continue", "confirm", "allow", "yes to all", "try again", "ใช่", "ตกลง", "ดำเนินการต่อ", "ยืนยัน"];
pub const NO: &[&str] = &["no", "cancel", "close", "skip", "don't replace", "do not replace", "keep both", "keep both files", "ไม่", "ยกเลิก", "ปิด", "ข้าม", "ไม่แทนที่", "เก็บทั้งสอง"];

/// What a control's words say it does, the strictest first. `None` when they say nothing.
pub fn says(name: &str) -> Option<Says> {
    let l = name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").replace(['’', '‘'], "'").replace('&', "").replace("...", "").replace('…', "");
    let l = l.trim();
    if l.is_empty() {
        return None;
    }
    // Looking before printing sends nothing.
    if has_word(l, &["print preview", "preview", "page setup", "ตัวอย่างก่อนพิมพ์"]) {
        return None;
    }
    let web = web_says(l);
    // Thai is written without spaces, so "ไม่บันทึก" holds "บันทึก": the longer words come first.
    let refuses = has_word(l, NO) && !has_word(l, YES) && !has_word(l, DELETE) && !matches!(web, Some(Web::Delete) | Some(Web::Buy));
    if has_word(l, DONT_SAVE) || refuses {
        return Some(if has_word(l, DONT_SAVE) { Says::DontSave } else { Says::No });
    }
    match web {
        Some(Web::Buy) => return Some(Says::Buy),
        Some(Web::Sign) if !has_word(l, YES) => return Some(Says::Sign),
        _ => {}
    }
    if has_word(l, DELETE) {
        return Some(Says::Delete);
    }
    if has_word(l, REPLACE) {
        return Some(Says::Replace);
    }
    if has_word(l, SAVE_AS) {
        return Some(Says::SaveAs);
    }
    if has_word(l, SEND) {
        return Some(Says::Send);
    }
    if has_word(l, SAVE) {
        return Some(Says::Save);
    }
    if has_word(l, YES) {
        return Some(Says::Yes);
    }
    match web {
        Some(Web::Send) => Some(Says::Send),
        Some(Web::Delete) => Some(Says::Delete),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_english_and_thai() {
        let cases = [
            ("Save", Some(Says::Save)),
            ("บันทึก", Some(Says::Save)),
            ("Save As", Some(Says::SaveAs)),
            ("Save As...", Some(Says::SaveAs)),
            ("บันทึกเป็น", Some(Says::SaveAs)),
            ("Don't Save", Some(Says::DontSave)),
            ("Don’t Save", Some(Says::DontSave)),
            ("ไม่บันทึก", Some(Says::DontSave)),
            ("Delete", Some(Says::Delete)),
            ("Delete Sheet", Some(Says::Delete)),
            ("ลบ", Some(Says::Delete)),
            ("Replace the file in the destination", Some(Says::Replace)),
            ("Replace All", Some(Says::Replace)),
            ("Share", Some(Says::Send)),
            ("Send a Copy", Some(Says::Send)),
            ("Email", Some(Says::Send)),
            ("Print", Some(Says::Send)),
            ("แชร์", Some(Says::Send)),
            ("Yes", Some(Says::Yes)),
            ("OK", Some(Says::Yes)),
            ("Cancel", Some(Says::No)),
            ("Skip this file", Some(Says::No)),
            ("ยกเลิก", Some(Says::No)),
            ("Buy now", Some(Says::Buy)),
            ("I agree", Some(Says::Sign)),
            ("Cancel order", Some(Says::Delete)),
            ("Print Preview", None),
            ("Bold", None),
            ("Font Size", None),
            ("Sheet1", None),
            ("Documents", None),
            ("Saved searches", None),
        ];
        for (name, want) in cases {
            assert_eq!(says(name), want, "{name}");
        }
    }
}
