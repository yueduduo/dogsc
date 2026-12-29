//! Linux compatibility adapter for the two COMPOUND_TEXT operations used
//! by zed-xim 0.4.0-zed. IBus on Ubuntu 20.04 sends GB2312 for Chinese
//! composition, including preedit events. The client calls expect() for
//! every conversion, so malformed spans must be handled locally.
use encoding_rs::{Encoding, EUC_JP, EUC_KR, GBK};
use std::convert::Infallible;

pub type DecodeError = Infallible;

pub fn utf8_to_compound_text(s: &str) -> Vec<u8> {
    [b"\x1b%G", s.as_bytes(), b"\x1b%@"].concat()
}

#[derive(Clone, Copy)]
enum Charset {
    Plain,
    Pairs(&'static Encoding),
    Unknown,
}

impl Charset {
    fn designated(code: u8) -> Self {
        match code {
            b'A' => Self::Pairs(GBK),    // GB2312
            b'B' => Self::Pairs(EUC_JP), // JIS X 0208
            b'C' => Self::Pairs(EUC_KR), // KS X 1001
            _ => Self::Unknown,
        }
    }
}

fn decode_segment(mut bytes: &[u8], left: Charset, right: Charset, out: &mut String) {
    if matches!((left, right), (Charset::Plain, Charset::Plain)) {
        out.push_str(&String::from_utf8_lossy(bytes));
        return;
    }
    while let Some((&first, rest)) = bytes.split_first() {
        bytes = rest;
        if first <= 0x20 {
            out.push(first as char);
            continue;
        }
        let charset = if first >= 0x80 { right } else { left };
        match charset {
            Charset::Plain => out.push(first as char),
            Charset::Unknown => out.push(char::REPLACEMENT_CHARACTER),
            Charset::Pairs(codec) => {
                let Some((&second, rest)) = bytes.split_first() else {
                    out.push(char::REPLACEMENT_CHARACTER);
                    break;
                };
                if !(0x21..=0x7e).contains(&(first & 0x7f))
                    || !(0x21..=0x7e).contains(&(second & 0x7f))
                {
                    out.push(char::REPLACEMENT_CHARACTER);
                    continue;
                }
                bytes = rest;
                // GL designations carry seven-bit pairs. EUC uses the
                // identical row and cell numbers with both high bits set.
                let pair = [first | 0x80, second | 0x80];
                out.push_str(&codec.decode_without_bom_handling(&pair).0);
            }
        }
    }
}

pub fn compound_text_to_utf8(mut bytes: &[u8]) -> Result<String, DecodeError> {
    let mut out = String::with_capacity(bytes.len());
    let mut left = Charset::Plain;
    let mut right = Charset::Plain;
    let mut utf8 = false;
    while !bytes.is_empty() {
        if bytes[0] != 0x1b {
            let len = bytes.iter().position(|&b| b == 0x1b).unwrap_or(bytes.len());
            let (run, rest) = bytes.split_at(len);
            if utf8 {
                out.push_str(&String::from_utf8_lossy(run));
            } else {
                decode_segment(run, left, right, &mut out);
            }
            bytes = rest;
            continue;
        }
        bytes = match bytes {
            [_, b'%', b'G', tail @ ..] => {
                utf8 = true;
                tail
            }
            [_, b'%', b'@', tail @ ..] => {
                utf8 = false;
                tail
            }
            [_, b'$', b'(', code, tail @ ..] => {
                left = Charset::designated(*code);
                tail
            }
            [_, b'$', b')', code, tail @ ..] => {
                right = Charset::designated(*code);
                tail
            }
            [_, b'$', code @ (b'A' | b'B' | b'C'), tail @ ..] => {
                left = Charset::designated(*code);
                tail
            }
            [_, b'(', b'B', tail @ ..] => {
                left = Charset::Plain;
                tail
            }
            [_, b'-', b'A', tail @ ..] => {
                right = Charset::Plain;
                tail
            }
            [_, tail @ ..] => {
                out.push(char::REPLACEMENT_CHARACTER);
                tail
            }
            [] => break,
        };
    }
    Ok(out)
}
