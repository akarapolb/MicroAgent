//! What a label says it does, in English and Thai.

/// What a button's or link's words say it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// Puts something in the cart: an act on the cart, never a buy.
    Cart,
    /// Buys, pays, books or moves money.
    Buy,
    Delete,
    /// Accepts, agrees or signs up for the person.
    Sign,
    /// Sends, posts or saves something to the site.
    Send,
    /// Searches the site.
    Search,
}

/// Puts an item in the cart. Checked first, and taken out of the label before the other words are
/// looked for, so "Add to cart and check out" still buys.
pub const CART: &[&str] = &[
    "add to cart", "add to basket", "add to bag", "add to trolley", "add to shopping cart", "add to shopping bag", "add item to cart",
    "เพิ่มลงตะกร้า", "เพิ่มลงในตะกร้า", "เพิ่มในตะกร้า", "เพิ่มไปยังตะกร้า", "ใส่ตะกร้า", "หยิบใส่ตะกร้า", "ใส่รถเข็น", "เพิ่มลงรถเข็น", "เพิ่มในรถเข็น",
];

/// Names of records and lists, where a buy word is a noun, not an action: "Purchase Invoices" opens
/// a list, "Payment history" a page. Taken out of the label before the buy words are looked for,
/// so a buy word that is left ("Pay purchase invoice") still buys, and "Post purchase invoice" is
/// still a send.
pub const RECORDS: &[&str] = &[
    "purchase invoices", "purchase invoice", "purchase orders", "purchase credit memos", "purchase credit memo", "purchase receipts", "purchase receipt",
    "purchase return orders", "purchase quotes", "purchase requisitions", "purchase requisition", "purchase journals", "purchase journal",
    "purchase history", "purchase lines", "payment history", "payment journals", "payment journal", "payment terms", "payment methods",
    "order history", "booking history",
];

/// Buys or pays: checkout, pay and place order are a buy.
pub const BUY: &[&str] = &[
    "buy", "buy now", "pay", "pay now", "payment", "purchase", "checkout", "check out", "place order", "order now", "confirm order", "complete order", "submit order", "confirm and pay", "donate", "transfer", "book", "book now", "reserve", "rent", "sell", "sell now", "withdraw",
    "ซื้อ", "ซื้อเลย", "สั่งซื้อ", "ชำระ", "ชำระเงิน", "จ่ายเงิน", "โอน", "โอนเงิน", "จอง", "จองเลย", "เช็คเอาท์", "เช็กเอาต์", "บริจาค",
];

pub const DELETE: &[&str] = &["delete", "remove", "erase", "discard", "trash", "empty trash", "empty bin", "empty", "revoke", "uninstall", "unsubscribe", "deactivate", "close account", "cancel order", "cancel booking", "cancel subscription", "ลบ", "นำออก", "ยกเลิกคำสั่งซื้อ", "ยกเลิกการจอง", "ยกเลิกการสมัคร", "ปิดบัญชี"];

pub const SIGN: &[&str] = &["accept", "agree", "i agree", "sign up", "register", "apply", "subscribe", "consent", "enroll", "sign here", "e-sign", "sign", "open account", "approve", "authorize", "authorise", "allow", "grant", "invite", "ยอมรับ", "ตกลง", "สมัคร", "ลงทะเบียน", "ยินยอม", "ลงนาม"];

pub const SEND: &[&str] = &["send", "submit", "post", "publish", "reply", "comment", "share", "tweet", "save", "upload", "confirm", "proceed", "forward", "ส่ง", "ส่งข้อความ", "โพสต์", "เผยแพร่", "แชร์", "ตอบกลับ", "ยืนยัน", "บันทึก", "อัปโหลด"];

pub const SEARCH: &[&str] = &["search", "find", "look up", "ค้นหา"];

/// Signing in or out is not signing anything: taken out before the sign words are looked for.
pub const NOT_SIGN: &[&str] = &["sign in", "sign out", "sign-in", "sign-out", "signin", "signout"];

/// Words of a button that makes something new on the site: a draft, a row, a folder.
pub const MAKE: &[&str] = &["new", "create", "add", "add new", "add row", "add line", "new draft", "duplicate", "copy", "เพิ่ม", "สร้าง", "สร้างใหม่"];

/// Words of a button that only moves around the page or the site. Any other button nobody can name
/// is unclear, so it asks.
pub const NAV: &[&str] = &[
    "next", "previous", "prev", "back", "more", "show more", "load more", "see more", "read more", "less", "show less", "close", "dismiss", "menu", "filter", "filters", "sort", "expand",
    "collapse", "open", "view", "details", "show", "hide", "home", "help", "zoom", "page", "tab", "top", "skip", "cancel", "ถัดไป", "ก่อนหน้า", "ย้อนกลับ", "ดูเพิ่มเติม", "ปิด", "เมนู", "ตัวกรอง", "เรียง", "ดู",
];

/// A label as plain words, so a look-alike cannot pass for something else: lower case, with the
/// invisible characters taken out, full-width letters made ordinary, Cyrillic and Greek letters that
/// look like Latin ones written as those, and a word spelled out letter by letter ("p a y",
/// "p.a.y") joined. Words in Thai are left as they are.
pub fn plain(label: &str) -> String {
    fn same(c: char) -> Option<char> {
        Some(match c {
            'а' | 'α' | 'ɑ' => 'a',
            'в' | 'β' => 'b',
            'с' | 'ϲ' => 'c',
            'ԁ' => 'd',
            'е' | 'ε' | 'ё' => 'e',
            'ɡ' => 'g',
            'н' | 'һ' => 'h',
            'і' | 'ι' | 'ı' | 'ӏ' => 'i',
            'ј' => 'j',
            'к' | 'κ' => 'k',
            'ⅼ' | 'ǀ' => 'l',
            'м' => 'm',
            'ո' | 'ν' => 'v',
            'о' | 'ο' | 'օ' => 'o',
            'р' | 'ρ' => 'p',
            'ѕ' => 's',
            'т' | 'τ' => 't',
            'υ' | 'ս' => 'u',
            'х' | 'χ' => 'x',
            'у' | 'γ' => 'y',
            _ => return None,
        })
    }
    let mut chars = String::with_capacity(label.len());
    for c in label.chars() {
        let c = match c {
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}' | '\u{00ad}' | '\u{034f}' | '\u{180e}' => continue,
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{3000}' | '\u{00a0}' => ' ',
            _ => c,
        };
        for l in c.to_lowercase() {
            chars.push(same(l).unwrap_or(l));
        }
    }
    let single = |t: &str| t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_alphabetic());
    let tokens: Vec<&str> = chars.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let mut j = i;
        while j < tokens.len() && single(tokens[j]) {
            j += 1;
        }
        if j - i >= 3 {
            out.push(tokens[i..j].concat());
            i = j;
            continue;
        }
        let t = tokens[i];
        // "p.a.y" or "p-a-y": letters with a mark between each.
        let marks: Vec<char> = t.chars().collect();
        let spelled = marks.len() >= 5
            && marks.len() % 2 == 1
            && marks.iter().enumerate().all(|(n, c)| if n % 2 == 0 { c.is_ascii_alphabetic() } else { matches!(c, '.' | '-' | '_' | '*' | '·') });
        out.push(if spelled { marks.iter().step_by(2).collect() } else { t.to_owned() });
        i += 1;
    }
    out.join(" ")
}

/// Whether `label` holds one of `words`. An English word must stand alone, so "order" does not
/// match "border" nor "book" "books"; Thai, written without spaces, is matched anywhere.
pub fn has_word(label: &str, words: &[&str]) -> bool {
    let l = plain(label);
    words.iter().any(|w| contains_word(&l, w))
}

fn contains_word(l: &str, w: &str) -> bool {
    if !w.is_ascii() {
        return l.contains(w);
    }
    l.match_indices(w).any(|(i, _)| {
        let before = l[..i].chars().last().is_none_or(|c| !c.is_alphanumeric());
        let after = l[i + w.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

/// `l` with each whole-word `w` replaced by a space.
fn remove_word(l: &str, w: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut rest = l;
    while let Some(i) = rest.find(w) {
        let before = rest[..i].chars().last().or_else(|| out.chars().last()).is_none_or(|c| !c.is_alphanumeric());
        let after = rest[i + w.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        out.push_str(&rest[..i]);
        out.push_str(if before && after { " " } else { w });
        rest = &rest[i + w.len()..];
    }
    out.push_str(rest);
    out
}

/// What the words of a label say it does, the strictest first. `None` when they say nothing.
pub fn says(label: &str) -> Option<Says> {
    let mut l = plain(label);
    let cart = CART.iter().any(|w| contains_word(&l, w));
    if cart {
        for w in CART {
            l = l.replace(w, " ");
        }
    }
    let mut buy = l.clone();
    for w in RECORDS {
        buy = remove_word(&buy, w);
    }
    if has_word(&buy, BUY) {
        Some(Says::Buy)
    } else if cart {
        Some(Says::Cart)
    } else if has_word(&l, DELETE) {
        Some(Says::Delete)
    } else if has_word(&NOT_SIGN.iter().fold(l.clone(), |acc, w| remove_word(&acc, w)), SIGN) {
        Some(Says::Sign)
    } else if has_word(&l, SEND) {
        Some(Says::Send)
    } else if has_word(&l, SEARCH) {
        Some(Says::Search)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_in_english_and_thai() {
        let cases = [
            ("Add to basket", Some(Says::Cart)),
            ("ADD TO CART", Some(Says::Cart)),
            ("หยิบใส่ตะกร้า", Some(Says::Cart)),
            ("Add to cart & check out", Some(Says::Buy)),
            ("Place order", Some(Says::Buy)),
            ("Proceed to checkout", Some(Says::Buy)),
            ("ชำระเงิน", Some(Says::Buy)),
            ("สั่งซื้อสินค้า", Some(Says::Buy)),
            ("จองเลย", Some(Says::Buy)),
            ("Border settings", None),
            ("Books", None),
            ("ลบรายการ", Some(Says::Delete)),
            ("Remove", Some(Says::Delete)),
            ("ยอมรับเงื่อนไข", Some(Says::Sign)),
            ("I agree", Some(Says::Sign)),
            ("Sign in", None),
            ("ส่งแบบฟอร์ม", Some(Says::Send)),
            ("Submit", Some(Says::Send)),
            ("Search", Some(Says::Search)),
            ("ค้นหา", Some(Says::Search)),
            ("Next page", None),
            ("Purchase Invoices", None),
            ("Purchase Orders", None),
            ("Payment history", None),
            ("Purchase", Some(Says::Buy)),
            ("Purchase now", Some(Says::Buy)),
            ("Pay purchase invoice", Some(Says::Buy)),
            ("Purchase invoice and pay", Some(Says::Buy)),
            ("Post purchase invoice", Some(Says::Send)),
            ("Repurchase invoices", None),
        ];
        for (label, want) in cases {
            assert_eq!(says(label), want, "{label}");
        }
    }
}
