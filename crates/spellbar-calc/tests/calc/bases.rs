use spellbar_calc::AnswerKind;

use crate::{calc, check_display, check_explanation, check_kind, check_none, check_raw};

#[test]
fn literals_and_conversions() {
    check_display(
        &calc(),
        &[
            ("0xff", "255"),
            ("0XFF", "255"),
            ("0b1010", "10"),
            ("0o17", "15"),
            ("0xffff_ffff", "4,294,967,295"),
            ("255 in hex", "0xFF"),
            ("255 to hexadecimal", "0xFF"),
            ("255 to binary", "0b1111 1111"),
            ("5 in bin", "0b101"),
            ("8 in octal", "0o10"),
            ("0xff to dec", "255"),
            ("0xff in decimal", "255"),
            ("0b1111 to hex", "0xF"),
            ("0xff + 1", "256"),
            ("0xff + 1 in hex", "0x100"),
            ("-255 in hex", "-0xFF"),
            ("2^64 in hex", "0x10000000000000000"),
            ("0x10 * 0x10", "256"),
        ],
    );
}

#[test]
fn raw_and_explanations() {
    check_raw(
        &calc(),
        &[
            ("255 to binary", "0b11111111"),
            ("255 in hex", "0xFF"),
            ("0xffff to dec", "65535"),
        ],
    );
    check_explanation(
        &calc(),
        &[
            ("255 in hex", "255 = 0xFF"),
            ("0xff to dec", "0xFF = 255"),
            ("0xff", "0xFF = 255"),
        ],
    );
    check_kind(
        &calc(),
        &[
            ("255 in hex", AnswerKind::Base),
            ("0xff", AnswerKind::Base),
            ("0xff + 1", AnswerKind::Math),
        ],
    );
}

#[test]
fn base_errors() {
    check_none(
        &calc(),
        &["1.5 in hex", "0xfg", "0x", "5 km in hex", "0b102"],
    );
}
