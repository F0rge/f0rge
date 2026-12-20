//! Extract catalogue metadata from the same handlers Actix registers.

use std::{collections::BTreeMap, error::Error, ffi::OsStr, fmt::Write, fs, path::Path};

use syn::{
    Attribute, Expr, ExprCall, ExprMethodCall, FnArg, GenericArgument, Item, ItemFn, Lit, Pat,
    PathArguments, Type, UseTree, Visibility,
    parse::{ParseStream, Parser},
    visit::{self, Visit},
};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=src/api");
    let mut files = Vec::new();
    api_files(Path::new("src/api"), "crate::api", &mut files)?;
    let mut models = BTreeMap::<String, Vec<&str>>::new();
    for (module, ast) in &files {
        for item in &ast.items {
            if let Some((name, true)) = model(item)? {
                models.entry(name).or_default().push(module);
            }
        }
    }
    let mut routes = Vec::new();
    for (module, ast) in &files {
        handlers(module, ast, &models, &mut routes)?;
    }
    routes.sort();

    let mut output = String::new();
    let mut typed = String::new();
    for (method, path, handler, access, body) in routes {
        writeln!(
            &mut output,
            "    ({method:?}, {path:?}, {handler:?}, {access:?}),"
        )?;
        if let Some(body) = body {
            writeln!(
                &mut typed,
                "    ({method:?}, {path:?}, {handler:?}, parse_body::<{body}>),"
            )?;
        }
    }
    let directory = std::env::var("OUT_DIR")?;
    fs::write(
        Path::new(&directory).join("mcp_handlers.rs"),
        format!("&[\n{output}]\n"),
    )?;
    fs::write(
        Path::new(&directory).join("mcp_body_models.rs"),
        format!("&[\n{typed}]\n"),
    )?;
    Ok(())
}

type Route = (String, String, String, Option<String>, Option<String>);

fn api_files(
    directory: &Path,
    module: &str,
    files: &mut Vec<(String, syn::File)>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path
            .file_stem()
            .and_then(OsStr::to_str)
            .ok_or("invalid API module filename")?;
        if path.is_dir() {
            api_files(&path, &format!("{module}::{name}"), files)?;
        } else if path.extension() == Some(OsStr::new("rs")) {
            let ast = syn::parse_file(&fs::read_to_string(&path)?)?;
            let module = if name == "mod" {
                module.to_owned()
            } else {
                format!("{module}::{name}")
            };
            files.push((module, ast));
        }
    }
    Ok(())
}

fn model(item: &Item) -> syn::Result<Option<(String, bool)>> {
    let (name, visibility) = match item {
        Item::Struct(item) => (&item.ident, &item.vis),
        Item::Enum(item) => (&item.ident, &item.vis),
        Item::Type(item) => (&item.ident, &item.vis),
        Item::Macro(item) if item.mac.path.is_ident("input") => {
            return (|tokens: ParseStream<'_>| {
                tokens.call(Attribute::parse_outer)?;
                let visibility: Visibility = tokens.parse()?;
                tokens.parse::<syn::Token![struct]>()?;
                let name: syn::Ident = tokens.parse()?;
                while !tokens.is_empty() {
                    tokens.step(|cursor| {
                        cursor
                            .token_tree()
                            .map(|(_, next)| ((), next))
                            .ok_or_else(|| cursor.error("invalid input declaration"))
                    })?;
                }
                Ok(Some((name.to_string(), visible(&visibility))))
            })
            .parse2(item.mac.tokens.clone());
        }
        _ => return Ok(None),
    };
    Ok(Some((name.to_string(), visible(visibility))))
}

fn visible(visibility: &Visibility) -> bool {
    match visibility {
        Visibility::Public(_) => true,
        Visibility::Restricted(restricted) => {
            restricted.path.is_ident("crate") || restricted.path.is_ident("super")
        }
        Visibility::Inherited => false,
    }
}

fn body_model(
    function: &ItemFn,
    module: &str,
    items: &[Item],
    models: &BTreeMap<String, Vec<&str>>,
) -> Option<String> {
    let mut bodies = function.sig.inputs.iter().filter_map(|arg| {
        let FnArg::Typed(arg) = arg else { return None };
        let Type::Path(ty) = &*arg.ty else {
            return None;
        };
        let wrapper = ty.path.segments.last()?;
        if wrapper.ident != "Json" && wrapper.ident != "OptionalJson" {
            return None;
        }
        let PathArguments::AngleBracketed(arguments) = &wrapper.arguments else {
            return None;
        };
        let GenericArgument::Type(Type::Path(ty)) = arguments.args.first()? else {
            return None;
        };
        Some(ty.path.get_ident().map(ToString::to_string))
    });
    let name = bodies.next()??;
    if bodies.next().is_some() {
        return None;
    }
    if models
        .get(&name)
        .is_some_and(|found| found.contains(&module))
    {
        return Some(format!("{module}::{name}"));
    }
    let mut imports = items.iter().filter_map(|item| match item {
        Item::Use(item) => named_import(&item.tree, &name, None),
        _ => None,
    });
    let path = imports.next()?;
    if imports.next().is_some() {
        return None;
    }
    let full = if let Some(path) = path.strip_prefix("super::") {
        format!("{}::{path}", module.rsplit_once("::")?.0)
    } else if let Some(path) = path.strip_prefix("self::") {
        format!("{module}::{path}")
    } else {
        path
    };
    let (parent, name) = full.rsplit_once("::")?;
    models.get(name)?.contains(&parent).then_some(full)
}

fn named_import(tree: &UseTree, local: &str, prefix: Option<&str>) -> Option<String> {
    let prepend = |name: &syn::Ident| match prefix {
        Some(prefix) => format!("{prefix}::{name}"),
        None => name.to_string(),
    };
    match tree {
        UseTree::Path(path) => named_import(&path.tree, local, Some(&prepend(&path.ident))),
        UseTree::Group(group) => {
            let mut matching = group
                .items
                .iter()
                .filter_map(|tree| named_import(tree, local, prefix));
            matching.next().filter(|_| matching.next().is_none())
        }
        UseTree::Name(name) if name.ident == local => Some(prepend(&name.ident)),
        UseTree::Rename(name) if name.rename == local => Some(prepend(&name.ident)),
        _ => None,
    }
}

fn handlers(
    module: &str,
    ast: &syn::File,
    models: &BTreeMap<String, Vec<&str>>,
    routes: &mut Vec<Route>,
) -> Result<(), Box<dyn Error>> {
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
            let body = access
                .as_ref()
                .and_then(|_| body_model(function, module, &ast.items, models));
            routes.push((
                method,
                path.value(),
                function.sig.ident.to_string(),
                access,
                body,
            ));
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
