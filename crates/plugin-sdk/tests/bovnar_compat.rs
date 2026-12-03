//! Documents written with Bovnar 2.1.0 (SDK 0.10.x) must read the same with the Bovnar version
//! the SDK pins now. Bovnar 2.2.0 keeps the format and the reader; only its writer prints
//! subnormal `float:16` and `float:32` values with fewer digits.
//!
//! The files in `tests/fixtures/bovnar-2.1.0/` are real output of 2.1.0, made once in a
//! throw-away workspace that held a copy of this crate and `bovnar = "=2.1.0"`:
//!
//! * `sdk-message.bvnr`: `bovnar::encode(&throw(), 64 * 1024)` of the SDK, linked against the
//!   2.1.0 C library, with the [`Throw`] value below.
//! * `typed-floats.bvnr`: `bovnar::Writer` of the 2.1.0 crate; `.v` with `write_uint` (width 32)
//!   and, in the struct `.msg`, every field of [`TypedFloats`] with `write_float` and the width
//!   in its name. The values are those `typed_floats_of_the_2_1_0_writer_read_back` expects.
//!
//! To add a case, build it the same way; never write these files by hand or with a newer Bovnar.
#![cfg(feature = "1.1")]

use mumcord_plugin_sdk::bovnar::{self, Message};
use serde::{Deserialize, Serialize};

const SDK_MESSAGE: &[u8] = include_bytes!("fixtures/bovnar-2.1.0/sdk-message.bvnr");
const TYPED_FLOATS: &[u8] = include_bytes!("fixtures/bovnar-2.1.0/typed-floats.bvnr");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Throw {
    player: String,
    round: u32,
    offset: i64,
    done: bool,
    note: Option<String>,
    speed: f64,
    drift: f64,
    epsilon: f64,
    smallest: f64,
    samples: Vec<f64>,
    grid: Vec<Vec<u8>>,
    hits: Vec<Hit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Hit {
    name: String,
    score: i32,
    weight: f64,
}

impl Message for Throw {
    fn version() -> u32 {
        2
    }
}

fn throw() -> Throw {
    Throw {
        player: "Grüße \"quoted\"\ttab".into(),
        round: 7,
        offset: -42,
        done: true,
        note: None,
        speed: 2.5,
        drift: -0.001_953_125,
        epsilon: 1.401_298_464_324_817e-45,
        smallest: 5e-324,
        samples: vec![0.0, 1e-7, 3.4e-39, 1.175_494_210_692_441e-38, 6.0e-8],
        grid: vec![vec![1, 2], vec![3, 4]],
        hits: vec![
            Hit {
                name: "Ann".into(),
                score: -1,
                weight: 1e-40,
            },
            Hit {
                name: "Bo".into(),
                score: 9,
                weight: 0.25,
            },
        ],
    }
}

/// The fields of `typed-floats.bvnr`. The reader hands every float over as the `f64` its
/// literal parses to; an `f32` field rounds that to the declared `float:32`.
#[derive(Debug, Deserialize, Serialize)]
struct TypedFloats {
    tiny32: f32,
    sub32: f32,
    wide_sub32: f32,
    neg_sub32: f32,
    min_normal32: f32,
    small32: f32,
    tiny16: f64,
    sub16: f64,
    min_normal16: f64,
    tiny64: f64,
    plain64: f64,
}

impl Message for TypedFloats {
    fn version() -> u32 {
        1
    }
}

/// The smallest positive `float:16` value; every subnormal binary16 is a multiple of it.
const F16_STEP: f64 = 1.0 / 16_777_216.0;

/// `value` in steps of [`F16_STEP`], rounded as a reader rounds a literal to `float:16`.
fn f16_steps(value: f64) -> f64 {
    (value / F16_STEP).round()
}

#[test]
fn sdk_document_of_2_1_0_reads_back() {
    let got = bovnar::decode::<Throw>(SDK_MESSAGE).expect("decodes");
    assert_eq!(got.version, 2);
    assert_eq!(got.message, throw());
}

/// The SDK formats numbers itself, so the writer change of Bovnar 2.2.0 does not reach its
/// documents: what SDK 0.11 sends is what SDK 0.10 sent, byte for byte.
#[test]
fn sdk_writes_the_bytes_2_1_0_wrote() {
    let bytes = bovnar::encode(&throw(), 64 * 1024).expect("encodes");
    assert_eq!(bytes, SDK_MESSAGE);
}

#[test]
fn typed_floats_of_the_2_1_0_writer_read_back() {
    let got = bovnar::decode::<TypedFloats>(TYPED_FLOATS).expect("decodes");
    assert_eq!(got.version, 1);
    let m = got.message;
    // Subnormal float:32 values, where 2.1.0 printed more digits than 2.2.0 does.
    assert_eq!(m.tiny32.to_bits(), 0x0000_0001);
    assert_eq!(m.sub32.to_bits(), 0x0000_1234);
    assert_eq!(m.wide_sub32.to_bits(), 0x007f_ffff);
    assert_eq!(m.neg_sub32.to_bits(), 0x8000_0400);
    // Normal float:32 values, which both versions print alike.
    assert_eq!(m.min_normal32, f32::MIN_POSITIVE);
    assert_eq!(m.small32, 1.0e-7_f32);
    // float:16: one step, a subnormal of 291 steps, and the smallest normal value (1024 steps).
    assert_eq!(f16_steps(m.tiny16), 1.0);
    assert_eq!(f16_steps(m.sub16), 291.0);
    assert_eq!(f16_steps(m.min_normal16), 1024.0);
    // float:64 is written unchanged.
    assert_eq!(m.tiny64.to_bits(), 1);
    assert_eq!(m.plain64, 0.1);
}
