use pyo3::prelude::*;
mod modules;
/// A Python module implemented in Rust.
#[pymodule]
fn rust_to_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(modules::reverse_string, m)?)?;
    m.add_function(wrap_pyfunction!(modules::count_vowels, m)?)?;
    m.add_function(wrap_pyfunction!(modules::is_palindrome, m)?)?;
    m.add_function(wrap_pyfunction!(modules::capitalize_words, m)?)?;
    m.add_function(wrap_pyfunction!(modules::are_anagrams, m)?)?;
    m.add_function(wrap_pyfunction!(modules::fib_recursive, m)?)?;
    m.add_function(wrap_pyfunction!(modules::fibonacci, m)?)?;
    m.add_function(wrap_pyfunction!(modules::factorial_fn, m)?)?;
    Ok(())
}
