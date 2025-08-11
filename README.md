### Rust_To_Py - The tool to compile rust code into python binaries.

## Overview

This Rust program is a code‑generation tool. It reads Rust source  
files from a `test` directory, parses each file into an **abstract syntax  
tree** (AST), transforms the parsed functions so they can be exposed to  
Python through the PyO3 library, and writes the  
transformed code into a `src/modules` directory. After all files have  
been processed the tool also generates `src/modules/mod.rs` and  
`src/lib.rs` to assemble the new modules into a Python module. Because  
the tool must understand and modify the structure of arbitrary Rust  
functions, it relies on the `syn` crate to parse source code into a rich  
syntax tree and on the `quote` crate to reconstruct Rust code from AST  
structures. In the end we run `maturin develop` to generate the python wheel of the codes and put them in a module.

### What is an Abstract Syntax Tree?

An **abstract syntax tree** is a tree‑shaped data structure used to  
represent the structure of program source code. In an AST, each  
node corresponds to a language construct such as a function, statement or  
expression. Unlike a concrete syntax tree (parse tree), an AST is  
“abstract” because it omits superficial syntax such as parentheses and  
punctuation; instead it captures only the essential structural  
information. Wikipedia defines an AST as "a tree representation of  
the abstract syntactic structure" of source code, where "each node of the  
tree denotes a construct occurring in the text" [en.wikipedia.org](https://en.wikipedia.org/wiki/Abstract_syntax_tree#:~:text=An%20abstract%20syntax%20tree%20,called%20just%20a%20syntax%20tree).  
Because it omits inessential details, an AST is easier to analyse and  
transform. ASTs are widely used in compilers as the intermediate  
representation of a program [en.wikipedia.org](https://en.wikipedia.org/wiki/Abstract_syntax_tree#:~:text=Abstract%20syntax%20trees%20are%20data,stages%20that%20the%20compiler%20requires). They can be  
annotated with additional information and edited without having to  
manipulate the original source code [en.wikipedia.org](https://en.wikipedia.org/wiki/Abstract_syntax_tree#:~:text=An%20AST%20has%20several%20properties,steps%20of%20the%20compilation%20process).

### Why use ASTs here?

The task of this program is to transform user‑written Rust functions so  
that they are exposed to Python. Each function must be annotated with  
`#[pyfunction]`, its return type must be changed to `PyResult<…>`, any  
internal call to the function must propagate errors (`?`), and all  
returns must be wrapped in `Ok(...)`. Performing these modifications  
reliably using string manipulation would be extremely brittle. By  
parsing the input with `syn`, the program obtains a structured  
representation of each file, allowing it to traverse and modify  
expressions and statements safely. The `syn` crate is designed for this  
purpose: it "parses a stream of Rust tokens into a syntax tree of Rust  
source code" [jeltef.github.io](https://jeltef.github.io/derive_more/syn/index.html#:~:text=Syn%20is%20a%20parsing%20library,tree%20of%20Rust%20source%20code) and provides data structures  
representing every valid Rust construct [jeltef.github.io](https://jeltef.github.io/derive_more/syn/index.html#:~:text=,syn%3A%3AExpr%20%20and%20%2011). Because  
every AST node carries span (location) information [jeltef.github.io](https://jeltef.github.io/derive_more/syn/index.html#:~:text=,detailed%20error%20messages%20pointing%20to),  
transformations can preserve accurate error reporting. Once modified,  
the AST can be converted back into readable source code using `quote` and  
`prettyplease`.

### The `quote` crate

After modifying the syntax tree, the program must reconstruct Rust code  
so that it can be compiled. The `quote` crate supplies the  
`quote!` macro for this purpose. It turns Rust syntax tree data  
structures into tokens of source code [jeltef.github.io](https://jeltef.github.io/derive_more/quote/index.html#:~:text=This%20crate%20provides%20the%20quote%21,into%20tokens%20of%20source%20code). Inside  
`quote!` we can write code as if we were writing ordinary Rust, but it  
is treated as data, and eventually hand it back to the  
compiler. This quasi‑quoting mechanism is central to procedural  
macros and code generators.

## Walk‑through of the code

The program starts by importing several crates. `quote` and  
`syn` provide quasi‑quoting and AST parsing capabilities; `proc_macro2::Span`  
and `syn::Ident` assist in generating identifiers with proper span  
information; `fs` and `Path` handle file I/O.

### `intrumentation_fn` – instrument a function

The core transformation happens in `intrumentation_fn`. This function  
receives a `syn::ItemFn`, which represents a parsed Rust function  
definition. It performs several modifications:

1. **Add the `#[pyfunction]` attribute.** Adding this attribute tells PyO3  
    that the function should be exported to Python. The attribute is  
    created using `syn::parse_quote!` and appended to the function’s  
    `attrs` vector.
    
2. **Adjust the return type.** The original return type is extracted.  
    If the function has no declared return type, the unit type `()` is used.  
    The return type is then set to `PyResult<original_type>`, making any  
    error automatically convert to a Python exception.
    
3. **Make the function public.** `func.vis` is replaced with  
    `syn::Visibility::Public(...)` so that the function can be used from  
    other modules.
    
4. **Propagate errors on recursive calls.** The function `add_question_marks_to_calls` is invoked  
    on the body. This helper searches the function body for calls to the  
    same function and wraps them in the `?` operator so that errors are  
    propagated.
    
5. **Wrap return statements.** The helpers `wrap_return_stmts` and  
    `wrap_return_expressions` traverse the body and wrap every `return` with  
    `Ok(...)` so the function returns a `PyResult`. If the last statement  
    is an expression (not a `return`), it is replaced with `return Ok(expr)`.
    

When these modifications are complete, the updated `syn::ItemFn` is  
returned.

### Handling return expressions

`wrap_return_expressions` and `wrap_return_stmts` recursively search  
through expressions and statements to find `return` expressions. When a  
return expression is found, its value is wrapped in `Ok(...)`. The  
function also descends into blocks, `if`/`else`, `match` arms and other  
constructs to ensure nested returns are wrapped. This guarantees that  
every early return returns a `PyResult`.

### Generating `mod.rs`

`generate_mod_rs` receives a list of module names and an output directory.  
It builds a `String` containing `pub mod module_name;` for each module  
and a re‑export line `pub use module_name::*;` so that symbols from the  
modules are re‑exported. The resulting file is written to  
`<output_folder>/mod.rs` using `fs::write`.

### Generating `lib.rs`

`generate_lib_rs` constructs the PyO3 module. It builds a vector of  
statements for adding each wrapped function to the module. For each  
function name, an identifier (`syn::Ident`) is created with a  
call‑site span, and quasi‑quotation is used to produce a statement  
like:

```rust
m.add_function(wrap_pyfunction!(modules::func_name, m)?)?;
```

These statements are spliced into a larger quasi‑quoted block that  
defines the Python module:

```rust
use pyo3::prelude::*;  mod modules;  /// A Python module implemented in Rust. #[pymodule] fn rust_to_py(m: &Bound<'_, PyModule>) -> PyResult<()> {     #(#add_fn_stmts)*     Ok(()) }
```

`parse2` converts the tokens to a `syn::File`, which is then  
pretty‑printed using the `prettyplease` crate. Finally the file is  
written to `<output_folder>/lib.rs`.

### `main` – orchestrating the transformation

The `main` function ties everything together:

1. It reads all files in the `test` directory using `fs::read_dir`.
    
2. For each file, the contents are read and parsed into a `syn::File`  
    AST with `syn::parse_str`[jeltef.github.io](https://jeltef.github.io/derive_more/syn/index.html#:~:text=Syn%20is%20a%20parsing%20library,tree%20of%20Rust%20source%20code). It then iterates  
    over the items in the file. If an item is a function (`syn::Item::Fn`),  
    it calls `intrumentation_fn` to transform it and records the  
    function’s name.
    
3. The modified AST is converted back to tokens via `quote!`, parsed  
    again into a `syn::File` (to ensure the resulting code is syntactically  
    valid), then formatted with `prettyplease::unparse`.
    
4. The formatted code is written into `src/modules/<original_filename>`.  
    The filename (without extension) is stored as a module name.
    
5. After all files are processed, `generate_mod_rs` and `generate_lib_rs`  
    are called with the accumulated module and function names. This  
    produces `src/modules/mod.rs` and `src/lib.rs` with the appropriate  
    declarations and PyO3 module definitions.
    

### Adding `?` to recursive calls

The helper functions `add_question_marks_to_calls` and `add_question_marks_to_expr`  
traverse statements and expressions to find calls to the function being  
instrumented. When a call matches the function name, it is replaced  
with the same call followed by `?`, so that any error is propagated.  
Because the AST representation retains the structure of expressions  
(including nested calls, binary operations, loops and match arms), it is  
possible to walk the tree recursively and modify only the relevant call  
sites without accidentally changing similar names in other contexts.

## Conclusion

By parsing Rust source files into an abstract syntax tree and using the  
`syn` and `quote` crates, the program can perform non‑trivial code  
transformations in a structured way. ASTs provide a clean separation  
between the syntactic structure of the code and its textual  
representation: they omit punctuation and delimiters, making them easier  
to modify [en.wikipedia.org](https://en.wikipedia.org/wiki/Abstract_syntax_tree#:~:text=An%20AST%20has%20several%20properties,steps%20of%20the%20compilation%20process). The `quote` macro then turns the  
modified AST back into Rust code that can be compiled. Together, these  
techniques allow the tool to automatically instrument functions and  
generate Python bindings without the brittle string processing.