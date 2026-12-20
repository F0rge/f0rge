//! Extract catalogue metadata from the same handlers Actix registers.

use std::{error::Error, ffi::OsStr, fmt::Write, fs, path::Path};

use syn::{
    Expr, ExprCall, ExprMethodCall, FnArg, Item, ItemFn, Lit, Pat, Type,
    visit::{self, Visit},
};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=src/api");
    let mut routes = Vec::new();
    handlers(Path::new("src/api"), &mut routes)?;
    routes.sort();

    let mut output = String::new();
    for (method, path, handler, access) in routes {
        writeln!(
            &mut output,
            "    ({method:?}, {path:?}, {handler:?}, {access:?}),"
        )?;
    }
    let directory = std::env::var("OUT_DIR")?;
    fs::write(
        Path::new(&directory).join("mcp_handlers.rs"),
        format!("&[\n{output}]\n"),
    )?;
    Ok(())
}

type Route = (String, String, String, Option<String>);

fn handlers(directory: &Path, routes: &mut Vec<Route>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            handlers(&path, routes)?;
        } else if path.extension() == Some(OsStr::new("rs")) {
            let ast = syn::parse_file(&fs::read_to_string(&path)?)?;
            let functions: Vec<_> = ast
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Fn(function) => Some(function),
                    _ => None,
                })
                .collect();

            for function in &functions {
                for attr in &function.attrs {
                    let Some(method) = attr.path().get_ident().map(ToString::to_string) else {
                        continue;
                    };
                    if !matches!(
                        method.as_str(),
                        "get" | "put" | "post" | "delete" | "patch" | "head" | "options" | "trace"
                    ) {
                        continue;
                    }
                    let fields = attr.parse_args_with(
                        syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated,
                    )?;
                    let Some(Expr::Lit(path)) = fields.first() else {
                        continue;
                    };
                    let Lit::Str(path) = &path.lit else {
                        continue;
                    };
                    let access = staff_argument(function)
                        .map(|name| guard(function, name, &functions, 0).unwrap_or_default());
                    routes.push((method, path.value(), function.sig.ident.to_string(), access));
                }
            }
        }
    }
    Ok(())
}

fn staff_argument(function: &ItemFn) -> Option<&syn::Ident> {
    function.sig.inputs.iter().find_map(|arg| {
        let FnArg::Typed(arg) = arg else {
            return None;
        };
        let (Pat::Ident(name), Type::Path(ty)) = (&*arg.pat, &*arg.ty) else {
            return None;
        };
        ty.path
            .segments
            .last()
            .filter(|part| part.ident == "Staff")?;
        Some(&name.ident)
    })
}

fn guard(
    function: &ItemFn,
    staff: &syn::Ident,
    functions: &[&ItemFn],
    depth: usize,
) -> Option<String> {
    if depth > 3 {
        return None;
    }
    let mut uses = StaffUses {
        staff,
        calls: Vec::new(),
        conditional: 0,
    };
    uses.visit_block(&function.block);
    let [Some(use_)] = &uses.calls[..] else {
        return None;
    };
    match use_ {
        StaffUse::Guard(key) => Some(key.clone()),
        StaffUse::Helper(name) => {
            let function = functions.iter().find(|f| f.sig.ident == name.as_str())?;
            guard(function, staff_argument(function)?, functions, depth + 1)
        }
    }
}

enum StaffUse {
    Guard(String),
    Helper(String),
}

struct StaffUses<'a> {
    staff: &'a syn::Ident,
    calls: Vec<Option<StaffUse>>,
    conditional: usize,
}

impl StaffUses<'_> {
    fn is_staff(&self, expr: &Expr) -> bool {
        matches!(expr, Expr::Path(path) if path.path.is_ident(self.staff))
    }

    fn is_receiver(&self, expr: &Expr) -> bool {
        self.is_staff(expr)
            || matches!(expr, Expr::MethodCall(call)
                if call.method == "snapshot"
                    && call.args.is_empty()
                    && self.is_staff(&call.receiver))
    }

    fn found(&mut self, use_: Option<StaffUse>) {
        self.calls
            .push(if self.conditional == 0 { use_ } else { None });
    }
}

impl<'ast> Visit<'ast> for StaffUses<'_> {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        let conditional = matches!(
            expr,
            Expr::If(_)
                | Expr::Match(_)
                | Expr::Loop(_)
                | Expr::ForLoop(_)
                | Expr::While(_)
                | Expr::Closure(_)
                | Expr::Async(_)
                | Expr::Binary(_)
        );
        self.conditional += usize::from(conditional);
        if self.is_staff(expr) {
            self.found(None);
        }
        visit::visit_expr(self, expr);
        self.conditional -= usize::from(conditional);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if self.is_receiver(&call.receiver) && (call.method == "run" || call.method == "run_steps")
        {
            let key = call.args.first().and_then(|expr| {
                let Expr::Path(path) = expr else {
                    return None;
                };
                if path.path.segments.len() != 2 || path.path.segments[0].ident != "Require" {
                    return None;
                }
                Some(StaffUse::Guard(path.path.segments[1].ident.to_string()))
            });
            self.found(key);
            for arg in &call.args {
                self.visit_expr(arg);
            }
        } else {
            visit::visit_expr_method_call(self, call);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if call.args.first().is_some_and(|first| self.is_staff(first)) {
            let helper = match &*call.func {
                Expr::Path(path) => path
                    .path
                    .get_ident()
                    .map(|name| StaffUse::Helper(name.to_string())),
                _ => None,
            };
            self.found(helper);
            for arg in call.args.iter().skip(1) {
                self.visit_expr(arg);
            }
        } else {
            visit::visit_expr_call(self, call);
        }
    }
}
