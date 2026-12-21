//! Native bindings share the same ordered input and report as the CLI.
#[cfg(any(feature = "node", feature = "python"))]
mod experiment;
#[cfg(any(feature = "node", feature = "python"))]
fn score(text: &str) -> Result<String, &'static str> {
    thread_local! {static ENGINE:std::cell::RefCell<tapelint_eval::Evaluator>=std::cell::RefCell::default();}
    let report = ENGINE.with(|e| e.borrow_mut().evaluate(text))?;
    serde_json::to_string(&report).map_err(|_| "report serialization failed")
}

#[cfg(any(feature = "node", feature = "python"))]
fn study(before: &str, after: Option<&str>, options: &str) -> Result<String, String> {
    use tapelint_eval::study::Study;
    let base = Study::read(before.as_bytes())?;
    let result = match after {
        None => base.replay(),
        Some(candidate) => base.compare_with(
            &Study::read(candidate.as_bytes())?,
            &serde_json::from_str(options).map_err(|_| "invalid comparison options")?,
        )?,
    };
    Ok(result.to_string())
}

#[cfg(any(feature = "node", feature = "python"))]
fn controls(config: &str, records: Option<&str>) -> Result<String, String> {
    use tapelint_eval::audit::{Audit, demo};
    let config = tapelint_eval::parse(config)?;
    if config.is_null() && records.is_none() {
        return Ok(demo().to_string());
    }
    let field = |k: &str| config[k].as_str().ok_or("invalid audit option");
    let audit = Audit::new(
        field("model")?,
        field("provider")?,
        field("provider_name")?,
        field("effort")?,
    )?;
    Ok(match records {
        None => audit.plan(),
        Some(rows) => audit.score(rows)?,
    }
    .to_string())
}

#[cfg(feature = "python")]
mod python {
    use pyo3::prelude::*;
    #[pyfunction]
    fn experiment_json(py: Python<'_>, input: &str) -> PyResult<String> {
        py.allow_threads(|| super::experiment::call(input, true))
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }
    #[pyfunction]
    #[pyo3(signature=(config,records=None))]
    fn audit_json(config: &str, records: Option<&str>) -> PyResult<String> {
        super::controls(config, records).map_err(pyo3::exceptions::PyValueError::new_err)
    }
    #[pyfunction]
    fn evaluate_json(input: &str) -> PyResult<String> {
        super::score(input).map_err(pyo3::exceptions::PyValueError::new_err)
    }
    #[pyfunction]
    #[pyo3(signature=(before,after=None,options="{}"))]
    fn study_json(before: &str, after: Option<&str>, options: &str) -> PyResult<String> {
        super::study(before, after, options).map_err(pyo3::exceptions::PyValueError::new_err)
    }
    #[pyfunction]
    fn cli(args: Vec<String>) -> i32 {
        let code = tapelint_cli::run_args(args);
        if code == std::process::ExitCode::SUCCESS {
            0
        } else if code == std::process::ExitCode::from(2) {
            2
        } else {
            1
        }
    }
    #[pymodule]
    fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add_function(wrap_pyfunction!(experiment_json, m)?)?;
        m.add_function(wrap_pyfunction!(audit_json, m)?)?;
        m.add_function(wrap_pyfunction!(evaluate_json, m)?)?;
        m.add_function(wrap_pyfunction!(study_json, m)?)?;
        m.add_function(wrap_pyfunction!(cli, m)?)
    }
}
#[cfg(feature = "node")]
#[napi_derive::napi]
pub fn evaluate_json(input: String) -> napi::Result<String> {
    score(&input).map_err(napi::Error::from_reason)
}

#[cfg(feature = "node")]
#[napi_derive::napi]
pub fn study_json(before: String, after: Option<String>, options: String) -> napi::Result<String> {
    study(&before, after.as_deref(), &options).map_err(napi::Error::from_reason)
}

#[cfg(feature = "node")]
#[napi_derive::napi]
pub fn audit_json(config: String, records: Option<String>) -> napi::Result<String> {
    controls(&config, records.as_deref()).map_err(napi::Error::from_reason)
}

#[cfg(feature = "node")]
#[napi_derive::napi]
pub fn experiment_json(input: String) -> napi::Result<String> {
    experiment::call(&input, false).map_err(napi::Error::from_reason)
}
#[cfg(feature = "node")]
pub struct Work(String);
#[cfg(feature = "node")]
impl napi::Task for Work {
    type Output = String;
    type JsValue = String;
    fn compute(&mut self) -> napi::Result<String> {
        experiment::call(&self.0, true).map_err(napi::Error::from_reason)
    }
    fn resolve(&mut self, _: napi::Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}
#[cfg(feature = "node")]
#[napi_derive::napi]
pub fn dispatch_json(input: String) -> napi::bindgen_prelude::AsyncTask<Work> {
    napi::bindgen_prelude::AsyncTask::new(Work(input))
}
