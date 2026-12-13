//! Inference with llama.cpp through `llama-cpp-2`.

use std::num::NonZeroU32;

use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaChatTemplate, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
use spellbar_ai::engine::{Model, Shape};
use spellbar_ai::ipc::{Message, ModelSpec, Sampling};
use spellbar_ai::tools::{CALL_CLOSE, CALL_OPEN};

/// Tokens read in one step while reading the prompt.
const BATCH: u32 = 512;

/// llama.cpp, set up once per process.
pub(crate) struct Backend(LlamaBackend);

impl Backend {
    pub(crate) fn init() -> Result<Self, String> {
        let mut backend = LlamaBackend::init()
            .map_err(|error| format!("Cannot start the inference backend: {error}"))?;
        // llama.cpp logs every tensor while loading; the app's log is not the place.
        if std::env::var_os("SPELLBAR_AI_LLAMA_LOG").is_none() {
            backend.void_logs();
        }
        Ok(Self(backend))
    }

    /// Loads a model file.
    pub(crate) fn load(&self, spec: &ModelSpec) -> Result<Loaded, String> {
        if !spec.path.is_file() {
            return Err(format!("The model file {} is missing", spec.path.display()));
        }
        let mut params = LlamaModelParams::default();
        if !spec.gpu {
            params = params.with_n_gpu_layers(0);
        }
        let model = LlamaModel::load_from_file(&self.0, &spec.path, &params)
            .map_err(|error| format!("Cannot load {}: {error}", spec.path.display()))?;
        // Models without a template get ChatML, which most small instruction models use.
        let template = model
            .chat_template(None)
            .or_else(|_| LlamaChatTemplate::new("chatml"))
            .map_err(|error| format!("The model has no usable chat template: {error}"))?;
        Ok(Loaded { model, template })
    }
}

/// The inference backends found: the CPU, and each GPU backend this build has with a device.
pub(crate) fn backends() -> Vec<String> {
    let mut names: Vec<String> = llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .map(|device| device.backend.to_lowercase())
        .collect();
    if names.is_empty() {
        names.push("cpu".into());
    }
    names.sort();
    names.dedup();
    names
}

/// A loaded model.
pub(crate) struct Loaded {
    model: LlamaModel,
    template: LlamaChatTemplate,
}

impl Loaded {
    /// A session for one request, with a fresh context of the request's size.
    pub(crate) fn session<'a>(
        &'a self,
        backend: &'a Backend,
        spec: &ModelSpec,
    ) -> Result<Session<'a>, String> {
        let trained = self.model.n_ctx_train().max(512);
        let n_ctx = if spec.context_length == 0 {
            trained.min(8192)
        } else {
            spec.context_length.min(trained)
        };
        let threads = if spec.threads == 0 {
            default_threads()
        } else {
            i32::try_from(spec.threads).unwrap_or(i32::MAX)
        };
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(n_ctx))
            .with_n_batch(BATCH)
            .with_n_threads(threads)
            .with_n_threads_batch(threads);
        let context = self
            .model
            .new_context(&backend.0, params)
            .map_err(|error| format!("Cannot create a context of {n_ctx} tokens: {error}"))?;
        Ok(Session {
            loaded: self,
            context,
            n_ctx,
            sampler: None,
            position: 0,
            last_logits: 0,
        })
    }

    fn prompt(&self, messages: &[Message]) -> Result<String, String> {
        let chat = messages
            .iter()
            .map(|message| {
                LlamaChatMessage::new(message.role.as_str().into(), message.content.clone())
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("The message cannot be read: {error}"))?;
        self.model
            .apply_chat_template(&self.template, &chat, true)
            .map_err(|error| format!("The chat template failed: {error}"))
    }

    fn tokenize(&self, messages: &[Message]) -> Result<Vec<LlamaToken>, String> {
        let prompt = self.prompt(messages)?;
        Ok(self.model.vocab().tokenize(prompt.as_bytes(), true, true))
    }
}

/// Threads for inference when the app leaves it to the sidecar: the cores, keeping one for the
/// rest of the computer, at most eight (more rarely helps memory-bound inference).
fn default_threads() -> i32 {
    let cores = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    i32::try_from(cores.saturating_sub(1).clamp(1, 8)).unwrap_or(4)
}

/// One request on a loaded model.
pub(crate) struct Session<'a> {
    loaded: &'a Loaded,
    context: LlamaContext<'a>,
    n_ctx: u32,
    sampler: Option<LlamaSampler>,
    /// Tokens in the context so far.
    position: i32,
    /// Index of the batch row whose logits the next token is sampled from.
    last_logits: i32,
}

impl Session<'_> {
    fn decode(&mut self, tokens: &[LlamaToken]) -> Result<(), String> {
        let mut batch = LlamaBatch::new(tokens.len().max(1), 1);
        let last = tokens.len().saturating_sub(1);
        for (i, token) in tokens.iter().enumerate() {
            batch
                .add(*token, self.position, &[0], i == last)
                .map_err(|error| format!("Cannot prepare the input: {error}"))?;
            self.position += 1;
        }
        self.context
            .decode(&mut batch)
            .map_err(|error| format!("Inference failed: {error}"))?;
        self.last_logits = batch.n_tokens() - 1;
        Ok(())
    }
}

impl Session<'_> {
    /// The grammar sampler that holds the answer to `shape`.
    fn grammar(&self, shape: Shape<'_>) -> Result<Option<LlamaSampler>, String> {
        let model = &self.loaded.model;
        match shape {
            Shape::Free => Ok(None),
            Shape::Json(schema) => {
                let grammar = schema_grammar(schema)?;
                LlamaSampler::grammar(model, &grammar, "root")
                    .map(Some)
                    .map_err(|error| format!("The answer's schema cannot be used: {error}"))
            }
            Shape::ToolCalls(schema) => {
                let grammar = tool_call_grammar(&schema_grammar(schema)?);
                // The opening tag is one token in models trained on it: trigger on that too.
                let opening = model.vocab().tokenize(CALL_OPEN.as_bytes(), false, true);
                let tokens = if opening.len() == 1 {
                    opening
                } else {
                    Vec::new()
                };
                LlamaSampler::grammar_lazy(model, &grammar, "root", [CALL_OPEN], &tokens)
                    .map(Some)
                    .map_err(|error| format!("The tools' schemas cannot be used: {error}"))
            }
        }
    }
}

/// The GBNF grammar of a JSON Schema.
fn schema_grammar(schema: &serde_json::Value) -> Result<String, String> {
    llama_cpp_2::json_schema_to_grammar(&schema.to_string())
        .map_err(|error| format!("The schema cannot be turned into a grammar: {error}"))
}

/// A grammar for one tool call, `<tool_call>` JSON `</tool_call>`, from the grammar of the
/// call's JSON (whose `root` is renamed).
fn tool_call_grammar(call: &str) -> String {
    let mut out = String::new();
    for line in call.lines() {
        match line.strip_prefix("root ::=") {
            Some(rest) => {
                out.push_str("tool-call-json ::=");
                out.push_str(rest);
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out.push_str("tool-call-ws ::= [ \\t\\n]*\n");
    out.push_str("root ::= \"");
    out.push_str(CALL_OPEN);
    out.push_str("\" tool-call-ws tool-call-json tool-call-ws \"");
    out.push_str(CALL_CLOSE);
    out.push_str("\"\n");
    out
}

impl Model for Session<'_> {
    fn context_length(&self) -> u32 {
        self.n_ctx
    }

    fn count_tokens(&mut self, messages: &[Message]) -> Result<u32, String> {
        let tokens = self.loaded.tokenize(messages)?;
        Ok(u32::try_from(tokens.len()).unwrap_or(u32::MAX))
    }

    fn start(
        &mut self,
        messages: &[Message],
        sampling: Sampling,
        shape: Shape<'_>,
    ) -> Result<(), String> {
        let tokens = self.loaded.tokenize(messages)?;
        self.context.clear_kv_cache();
        self.position = 0;
        for chunk in tokens.chunks(BATCH as usize) {
            self.decode(chunk)?;
        }
        let n_vocab = self.loaded.model.n_vocab();
        let mut chain = Vec::new();
        if let Some(grammar) = self.grammar(shape)? {
            chain.push(grammar);
        }
        if sampling.temperature <= 0.0 {
            chain.push(LlamaSampler::greedy());
        } else {
            chain.extend([
                LlamaSampler::penalties(n_vocab, 64, 1.1, 0.0, 0.0),
                LlamaSampler::top_k(40),
                LlamaSampler::top_p(sampling.top_p, 1),
                LlamaSampler::min_p(0.05, 1),
                LlamaSampler::temp(sampling.temperature),
                LlamaSampler::dist(sampling.seed),
            ]);
        }
        self.sampler = Some(LlamaSampler::chain_simple(chain));
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        let sampler = self.sampler.as_mut().ok_or("The answer was not started")?;
        let token = sampler.sample(&self.context, self.last_logits);
        let vocab = self.loaded.model.vocab();
        if vocab.is_eog(token) {
            return Ok(None);
        }
        let piece = vocab.token_to_piece(token, false, None);
        if u32::try_from(self.position).unwrap_or(u32::MAX) >= self.n_ctx {
            return Ok(Some(piece));
        }
        self.decode(&[token])?;
        Ok(Some(piece))
    }
}
