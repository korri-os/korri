//! The answer schema guard (ADR 0121): korrid, not the provider, decides
//! whether an answer fits the caller's JSON Schema.

use serde_json::Value;

use super::failure;
use crate::RpcFailure;

/// Where the caller's schema lives inside the compiler. It is never fetched.
const LOCATION: &str = "urn:korri:ai-answer-schema";

/// A compiled answer schema.
pub(crate) struct AnswerSchema {
    schemas: boon::Schemas,
    index: boon::SchemaIndex,
}

/// The schema stands alone: a `$ref` to anything outside it fails, so a
/// schema can never make korrid read a file or the network.
struct NoLoader;
impl boon::UrlLoader for NoLoader {
    fn load(&self, url: &str) -> Result<Value, Box<dyn std::error::Error>> {
        Err(format!("the answer schema may not refer to {url}").into())
    }
}

impl AnswerSchema {
    /// `InvalidSchema` when the value is not a JSON Schema korrid can use.
    pub(crate) fn compile(schema: &Value) -> Result<Self, RpcFailure> {
        let invalid =
            |why: String| failure("InvalidSchema", format!("The schema is not usable: {why}"));
        let mut compiler = boon::Compiler::new();
        compiler.use_loader(Box::new(NoLoader));
        compiler.set_default_draft(boon::Draft::V2020_12);
        compiler
            .add_resource(LOCATION, schema.clone())
            .map_err(|error| invalid(error.to_string()))?;
        let mut schemas = boon::Schemas::new();
        let index = compiler
            .compile(LOCATION, &mut schemas)
            .map_err(|error| invalid(error.to_string()))?;
        Ok(Self { schemas, index })
    }

    /// The answer as JSON when it fits; `AnswerNotJson` or
    /// `AnswerDoesNotFitSchema` when it does not.
    pub(crate) fn check(&self, answer: &str) -> Result<Value, RpcFailure> {
        let json: Value = serde_json::from_str(answer.trim()).map_err(|error| {
            failure(
                "AnswerNotJson",
                format!("The AI answer is not JSON ({error}). Korri refused it."),
            )
        })?;
        self.schemas.validate(&json, self.index).map_err(|error| {
            // boon's report is a tree, one line per cause under a header
            // that names the schema; keep the causes on one line.
            let report = format!("{error:#}");
            let causes = report
                .lines()
                .skip(1)
                .map(|line| line.trim().trim_start_matches("- "))
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("; ");
            failure(
                "AnswerDoesNotFitSchema",
                format!("The AI answer does not fit the schema. Korri refused it: {causes}"),
            )
        })?;
        Ok(json)
    }
}
