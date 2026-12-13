//! Writes a tiny Llama-architecture GGUF model with random weights: a few hundred kilobytes
//! that llama.cpp loads and runs like any model, so the sidecar is tested end to end without
//! downloading one. Its answers are random words from its small vocabulary.
//!
//! Shared by the sidecar's tests and the `tiny-model` example, which writes one for trying
//! the app (`cargo run -p spellbar-ai-host --example tiny-model -- out.gguf`).

use std::io::{self, Write};
use std::path::Path;

const EMBED: u64 = 64;
const FEED_FORWARD: u64 = 128;
const HEADS: u64 = 4;
const LAYERS: u64 = 2;
const CONTEXT: u32 = 2048;
const ALIGNMENT: u64 = 32;

const WORDS: &[&str] = &[
    "the", "a", "model", "answer", "local", "small", "text", "word", "is", "runs", "on", "your",
    "computer", "and", "it", "writes", "this", "random", "short", "line", "with", "every", "token",
    "quick", "bar", "chat", "spell", "test", "fine", "works", "here", "now", "light", "fast",
    "simple", "kind", "of", "to", "in", "for",
];

/// The tokens: unknown, begin, end, the chat markers, the words, and the 256 bytes.
fn vocabulary() -> Vec<(String, f32, i32)> {
    let mut tokens = vec![
        ("<unk>".to_owned(), 0.0, 2),
        ("<s>".to_owned(), 0.0, 3),
        ("</s>".to_owned(), 0.0, 3),
        ("<|im_start|>".to_owned(), 0.0, 3),
        ("<|im_end|>".to_owned(), 0.0, 3),
    ];
    for (i, word) in WORDS.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "a few dozen words")]
        let score = -(i as f32);
        tokens.push((format!("\u{2581}{word}"), score, 1));
    }
    for byte in 0..=255u8 {
        tokens.push((format!("<0x{byte:02X}>"), -1000.0, 6));
    }
    tokens
}

struct Writer<W: Write> {
    out: W,
}

impl<W: Write> Writer<W> {
    fn u32(&mut self, value: u32) -> io::Result<()> {
        self.out.write_all(&value.to_le_bytes())
    }
    fn u64(&mut self, value: u64) -> io::Result<()> {
        self.out.write_all(&value.to_le_bytes())
    }
    fn string(&mut self, value: &str) -> io::Result<()> {
        self.u64(value.len() as u64)?;
        self.out.write_all(value.as_bytes())
    }
    fn key(&mut self, key: &str, kind: u32) -> io::Result<()> {
        self.string(key)?;
        self.u32(kind)
    }
    fn kv_u32(&mut self, key: &str, value: u32) -> io::Result<()> {
        self.key(key, 4)?;
        self.u32(value)
    }
    fn kv_f32(&mut self, key: &str, value: f32) -> io::Result<()> {
        self.key(key, 6)?;
        self.out.write_all(&value.to_le_bytes())
    }
    fn kv_string(&mut self, key: &str, value: &str) -> io::Result<()> {
        self.key(key, 8)?;
        self.string(value)
    }
}

/// The tensors of the model: names and dimensions.
fn tensors(n_vocab: u64) -> Vec<(String, Vec<u64>)> {
    let mut tensors: Vec<(String, Vec<u64>)> = vec![
        ("token_embd.weight".into(), vec![EMBED, n_vocab]),
        ("output_norm.weight".into(), vec![EMBED]),
        ("output.weight".into(), vec![EMBED, n_vocab]),
    ];
    for layer in 0..LAYERS {
        let name = |part: &str| format!("blk.{layer}.{part}.weight");
        tensors.extend([
            (name("attn_norm"), vec![EMBED]),
            (name("attn_q"), vec![EMBED, EMBED]),
            (name("attn_k"), vec![EMBED, EMBED]),
            (name("attn_v"), vec![EMBED, EMBED]),
            (name("attn_output"), vec![EMBED, EMBED]),
            (name("ffn_norm"), vec![EMBED]),
            (name("ffn_gate"), vec![EMBED, FEED_FORWARD]),
            (name("ffn_up"), vec![EMBED, FEED_FORWARD]),
            (name("ffn_down"), vec![FEED_FORWARD, EMBED]),
        ]);
    }
    tensors
}

/// Writes the model to `path`.
pub fn write(path: &Path) -> io::Result<()> {
    let vocabulary = vocabulary();
    let tensors = tensors(vocabulary.len() as u64);
    let mut bytes = Vec::new();
    let mut w = Writer { out: &mut bytes };
    w.out.write_all(b"GGUF")?;
    w.u32(3)?;
    w.u64(tensors.len() as u64)?;
    w.u64(17)?;
    metadata(&mut w, &vocabulary)?;

    let mut offset = 0u64;
    let mut sizes = Vec::new();
    for (name, dims) in &tensors {
        w.string(name)?;
        w.u32(u32::try_from(dims.len()).unwrap_or(0))?;
        for dim in dims {
            w.u64(*dim)?;
        }
        w.u32(0)?; // F32
        w.u64(offset)?;
        let size = dims.iter().product::<u64>() * 4;
        sizes.push(size);
        offset += size.div_ceil(ALIGNMENT) * ALIGNMENT;
    }
    pad(&mut bytes);
    weights(&mut bytes, &tensors, &sizes);
    std::fs::write(path, bytes)
}

/// The 17 key-value pairs: the architecture, its sizes and the tokenizer.
fn metadata<W: Write>(w: &mut Writer<W>, vocabulary: &[(String, f32, i32)]) -> io::Result<()> {
    let n_vocab = vocabulary.len() as u64;
    w.kv_string("general.architecture", "llama")?;
    w.kv_string("general.name", "Spellbar tiny test model")?;
    w.kv_u32("general.alignment", u32::try_from(ALIGNMENT).unwrap_or(32))?;
    w.kv_u32("llama.context_length", CONTEXT)?;
    w.kv_u32("llama.embedding_length", u32::try_from(EMBED).unwrap_or(0))?;
    w.kv_u32("llama.block_count", u32::try_from(LAYERS).unwrap_or(0))?;
    w.kv_u32(
        "llama.feed_forward_length",
        u32::try_from(FEED_FORWARD).unwrap_or(0),
    )?;
    w.kv_u32(
        "llama.attention.head_count",
        u32::try_from(HEADS).unwrap_or(0),
    )?;
    w.kv_u32(
        "llama.attention.head_count_kv",
        u32::try_from(HEADS).unwrap_or(0),
    )?;
    w.kv_f32("llama.attention.layer_norm_rms_epsilon", 1e-5)?;
    w.kv_string("tokenizer.ggml.model", "llama")?;
    w.key("tokenizer.ggml.tokens", 9)?;
    w.u32(8)?;
    w.u64(n_vocab)?;
    for (token, _, _) in vocabulary {
        w.string(token)?;
    }
    w.key("tokenizer.ggml.scores", 9)?;
    w.u32(6)?;
    w.u64(n_vocab)?;
    for (_, score, _) in vocabulary {
        w.out.write_all(&score.to_le_bytes())?;
    }
    w.key("tokenizer.ggml.token_type", 9)?;
    w.u32(5)?;
    w.u64(n_vocab)?;
    for (_, _, kind) in vocabulary {
        w.out.write_all(&kind.to_le_bytes())?;
    }
    w.kv_u32("tokenizer.ggml.bos_token_id", 1)?;
    w.kv_u32("tokenizer.ggml.eos_token_id", 4)?;
    w.kv_string(
        "tokenizer.chat_template",
        "{% for message in messages %}{{'<|im_start|>' + message['role'] + '\n' + \
         message['content'] + '<|im_end|>' + '\n'}}{% endfor %}{% if add_generation_prompt \
         %}{{ '<|im_start|>assistant\n' }}{% endif %}",
    )
}

/// Random weights (norms are 1), each tensor padded to the alignment.
fn weights(bytes: &mut Vec<u8>, tensors: &[(String, Vec<u64>)], sizes: &[u64]) {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    for ((name, _), size) in tensors.iter().zip(sizes.iter().copied()) {
        let norm = name.contains("norm");
        for _ in 0..size / 4 {
            let value = if norm {
                1.0f32
            } else {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                #[expect(clippy::cast_precision_loss, reason = "random weights")]
                let unit = (seed >> 40) as f32 / (1u64 << 24) as f32;
                (unit - 0.5) * 0.4
            };
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        pad(bytes);
    }
}

fn pad(bytes: &mut Vec<u8>) {
    while !(bytes.len() as u64).is_multiple_of(ALIGNMENT) {
        bytes.push(0);
    }
}
