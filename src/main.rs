use quote::quote;
use std::fs;
use std::path::Path;
use proc_macro2::Span;
use syn::{parse2, Ident};

fn intrumentation_fn(mut func: syn::ItemFn) -> syn::ItemFn {
    // Adding the pyfunction attribute to the function
    // and changing the return type to PyResult<T>
    let attr: syn::Attribute = syn::parse_quote!(#[pyfunction]);
    func.attrs.push(attr);

    let original_return_type = match &func.sig.output {
        syn::ReturnType::Default => syn::parse_quote!(()), // If no return type, use ()
        syn::ReturnType::Type(_, ty) => ty.as_ref().clone(), // Extract the existing type
    };

    let output: syn::ReturnType = syn::parse_quote!(-> PyResult<#original_return_type>);
    func.sig.output = output;
    func.vis = syn::Visibility::Public(syn::token::Pub::default());

    let func_name = func.sig.ident.to_string();

    // Add ? to all calls to this function
    add_question_marks_to_calls(&mut func.block.stmts, &func_name);

    // Handling the return cases
    wrap_return_stmts(&mut func.block.stmts);

    if let Some(last) = func.block.stmts.last_mut() {
        // Only if the last statement is an Expr (not a return)
        match last {
            syn::Stmt::Expr(expr, _) => {
                // Don't double-wrap if already a return!
                if !matches!(expr, syn::Expr::Return(_)) {
                    let original = expr.clone();
                    let wrapped: syn::Stmt = syn::parse_quote! {
                        return Ok(#original);
                    };
                    *last = wrapped;
                }
            }
            _ => {}
        }
    }

    // Return the modified function
    return func;
}

fn wrap_return_expressions(expr: &mut syn::Expr) {
    match expr {
        syn::Expr::Return(syn::ExprReturn {
            expr: Some(boxed), ..
        }) => {
            let wrapped_expr: syn::Expr = syn::parse_quote! { Ok(#boxed) };
            let new_return = syn::ExprReturn {
                attrs: vec![],
                return_token: syn::token::Return::default(),
                expr: Some(Box::new(wrapped_expr)),
            };
            *expr = syn::Expr::Return(new_return);
        }
        syn::Expr::Block(block) => wrap_return_stmts(&mut block.block.stmts),
        syn::Expr::If(expr_if) => {
            wrap_return_stmts(&mut expr_if.then_branch.stmts);

            if let Some(last_stmt) = expr_if.then_branch.stmts.last_mut() {
                if let syn::Stmt::Expr(expr, None) = last_stmt {
                    wrap_return_expressions(expr);
                }
            }

            if let Some((_, else_expr)) = &mut expr_if.else_branch {
                wrap_return_expressions(else_expr);
            }
        }
        syn::Expr::Match(expr_match) => {
            for arm in &mut expr_match.arms {
                wrap_return_expressions(&mut arm.body);
            }
        }
        _ => {}
    }
}

fn wrap_return_stmts(stmts: &mut Vec<syn::Stmt>) {
    for stmt in stmts.iter_mut() {
        match stmt {
            syn::Stmt::Expr(expr, _) => wrap_return_expressions(expr),
            _ => {}
        }
    }
}

fn generate_mod_rs(module_names: &[String], output_folder: &str) {
    let mut mod_content = String::new();
    
    // Add module declarations
    for module_name in module_names {
        mod_content.push_str(&format!("pub mod {};\n", module_name));
    }

    mod_content.push_str("\n// Re-exports\n");
    for module_name in module_names {
        mod_content.push_str(&format!("pub use {}::*;\n", module_name));
    }
    
    let mod_rs_path = Path::new(output_folder).join("mod.rs");
    fs::write(mod_rs_path, mod_content).expect("Failed to write mod.rs file");
    
    println!("Generated mod.rs with {} modules", module_names.len());
}

fn generate_lib_rs(function_names: &[String], output_folder: &str) {
    let add_fn_stmts: Vec<syn::Stmt> = function_names
        .iter()
        .map(|name| {
            let ident = Ident::new(name, Span::call_site());
            let tokens = quote! {
                m.add_function(wrap_pyfunction!(modules::#ident, m)?)?;
            };
            parse2(tokens).expect("failed to build add_function statement")
        })
        .collect();

    let file_tokens = quote! {
        use pyo3::prelude::*;

        mod modules;

        /// A Python module implemented in Rust.
        #[pymodule]
        fn rust_to_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
            #(#add_fn_stmts)*
            Ok(())
        }
    };

    let ast: syn::File = parse2(file_tokens).expect("failed to parse tokens as syn::File");
    let lib_content = prettyplease::unparse(&ast);

    // Write to <output_folder>/src/lib.rs (make dirs if needed)
    let lib_path = Path::new(output_folder).join("lib.rs");
    if let Some(parent) = lib_path.parent() {
        fs::create_dir_all(parent).expect("failed to create output directories");
    }
    fs::write(&lib_path, lib_content).expect("failed to write lib.rs");

    println!("Wrote the lib.rs file with {} function definitions", function_names.len());
}

fn main() {
    let paths = fs::read_dir("test").expect("Failed to read test directory");
    let mut module_names = Vec::new();
    let mut function_names: Vec<String> = Vec::new();

    for path in paths {
        let code = fs::read_to_string(path.as_ref().unwrap().path()).expect("Failed to read file");
        let mut ast: syn::File = syn::parse_str(&code).expect("Failed to parse file");
        let mut new_items = Vec::new();
        for item in ast.items {
            match item {
                syn::Item::Fn(func) => {
                    let new_func = intrumentation_fn(func);
                    // Add the function name to the list
                    function_names.push(new_func.sig.ident.to_string());
                    new_items.push(syn::Item::Fn(new_func));
                }
                other => new_items.push(other),
            }
        }
        ast.items = new_items;
        let generated = quote! { #ast };

        let file_content: syn::File = parse2(generated).expect("Failed to parse generated code");
        let formatted = prettyplease::unparse(&file_content);

        let output_folder = "src/modules";
        fs::create_dir_all(output_folder).expect("Failed to create output directory");
        let output_file_name: &String = &path.as_ref().unwrap().file_name().display().to_string();
        let output_path = fs::canonicalize(output_folder)
            .map(|p| p.join(output_file_name))
            .or_else(|_| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "Output directory not found",
                ))
            });
        if let Ok(path) = output_path {
            let content = format!("use pyo3::prelude::*;\n{}", formatted.to_string());
            fs::write(path, content).expect("Failed to write output file");

            // Extract module name (filename without extension)
            if let Some(module_name) = Path::new(&output_file_name)
                .file_stem()
                .and_then(|s| s.to_str()) 
            {
                module_names.push(module_name.to_string());
            }
        } else {
            eprintln!("Failed to resolve output path");
        }
    }

    // Generate mod.rs file
    generate_mod_rs(&module_names, "src/modules");

    // Generate lib.rs file
    generate_lib_rs(&function_names, "src");
}

// Helper function to add ? to function calls that match the current function name
fn add_question_marks_to_calls(stmts: &mut Vec<syn::Stmt>, func_name: &str) {
    for stmt in stmts.iter_mut() {
        match stmt {
            syn::Stmt::Expr(expr, _) => {
                add_question_marks_to_expr(expr, func_name);
            }
            _ => {}
        }
    }
}

fn add_question_marks_to_expr(expr: &mut syn::Expr, func_name: &str) {
    match expr {
        syn::Expr::Call(call) => {
            // Check if this is a call to the function we're instrumenting
            if let syn::Expr::Path(path) = &*call.func {
                if let Some(last_segment) = path.path.segments.last() {
                    if last_segment.ident == func_name {
                        // Wrap the call with a try operator (?)
                        let new_expr: syn::Expr = syn::parse_quote! { #call? };
                        *expr = new_expr;
                        return; // Don't recurse into the modified expression
                    }
                }
            }
            
            // Recurse into arguments
            for arg in &mut call.args {
                add_question_marks_to_expr(arg, func_name);
            }
        }
        syn::Expr::Binary(binary) => {
            add_question_marks_to_expr(&mut binary.left, func_name);
            add_question_marks_to_expr(&mut binary.right, func_name);
        }
        syn::Expr::Unary(unary) => {
            add_question_marks_to_expr(&mut unary.expr, func_name);
        }
        syn::Expr::Paren(paren) => {
            add_question_marks_to_expr(&mut paren.expr, func_name);
        }
        syn::Expr::Block(block) => {
            add_question_marks_to_calls(&mut block.block.stmts, func_name);
        }
        syn::Expr::If(expr_if) => {
            add_question_marks_to_expr(&mut expr_if.cond, func_name);
            add_question_marks_to_calls(&mut expr_if.then_branch.stmts, func_name);
            if let Some((_, else_expr)) = &mut expr_if.else_branch {
                add_question_marks_to_expr(else_expr, func_name);
            }
        }
        syn::Expr::Match(expr_match) => {
            add_question_marks_to_expr(&mut expr_match.expr, func_name);
            for arm in &mut expr_match.arms {
                if let Some(guard) = &mut arm.guard {
                    add_question_marks_to_expr(&mut guard.1, func_name);
                }
                add_question_marks_to_expr(&mut arm.body, func_name);
            }
        }
        syn::Expr::Loop(expr_loop) => {
            add_question_marks_to_calls(&mut expr_loop.body.stmts, func_name);
        }
        syn::Expr::While(expr_while) => {
            add_question_marks_to_expr(&mut expr_while.cond, func_name);
            add_question_marks_to_calls(&mut expr_while.body.stmts, func_name);
        }
        syn::Expr::ForLoop(expr_for) => {
            add_question_marks_to_expr(&mut expr_for.expr, func_name);
            add_question_marks_to_calls(&mut expr_for.body.stmts, func_name);
        }
        syn::Expr::Assign(assign) => {
            add_question_marks_to_expr(&mut assign.left, func_name);
            add_question_marks_to_expr(&mut assign.right, func_name);
        }
        syn::Expr::Field(field) => {
            add_question_marks_to_expr(&mut field.base, func_name);
        }
        syn::Expr::Index(index) => {
            add_question_marks_to_expr(&mut index.expr, func_name);
            add_question_marks_to_expr(&mut index.index, func_name);
        }
        syn::Expr::MethodCall(method_call) => {
            add_question_marks_to_expr(&mut method_call.receiver, func_name);
            for arg in &mut method_call.args {
                add_question_marks_to_expr(arg, func_name);
            }
        }
        syn::Expr::Return(ret) => {
            if let Some(expr) = &mut ret.expr {
                add_question_marks_to_expr(expr, func_name);
            }
        }
        syn::Expr::Array(array) => {
            for elem in &mut array.elems {
                add_question_marks_to_expr(elem, func_name);
            }
        }
        syn::Expr::Tuple(tuple) => {
            for elem in &mut tuple.elems {
                add_question_marks_to_expr(elem, func_name);
            }
        }
        _ => {
            // For other expression types, we don't need to recurse or they don't contain calls
        }
    }
}