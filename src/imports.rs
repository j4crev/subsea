use crate::ast::{
    AddressTerm, ControlTarget, DataItem, ImportDeclaration, Instruction, Label, MemoryDeclaration,
    MemoryValue, Operand, Program,
};
use crate::diagnostic::{ProgramOrigins, SourceMap};
use crate::lexer::lex_with_spans;
use crate::parser::Parser;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub struct LoadedProgram {
    pub program: Program,
    pub origins: ProgramOrigins,
}

pub fn load_program_with_origins_options(
    path: &Path,
    require_main: bool,
) -> Result<LoadedProgram, String> {
    let mut resolver = ImportResolver::new();
    resolver.load_root(path, require_main)
}

struct ImportResolver {
    modules: HashMap<PathBuf, ParsedModule>,
    module_order: Vec<PathBuf>,
    loading: Vec<PathBuf>,
    next_module_id: usize,
}

struct ParsedModule {
    program: Program,
    module_id: usize,
    origins: ProgramOrigins,
    resolved_imports: Vec<(PathBuf, Vec<String>)>,
}

impl ImportResolver {
    fn new() -> Self {
        Self {
            modules: HashMap::new(),
            module_order: Vec::new(),
            loading: Vec::new(),
            next_module_id: 0,
        }
    }

    fn load_root(&mut self, path: &Path, require_main: bool) -> Result<LoadedProgram, String> {
        let path = canonical_path(path)?;
        self.begin_loading(&path)?;
        let result = (|| {
            let (mut program, mut origins) = parse_file(&path, require_main)?;
            let root_imports = self.resolve_module_graph(&mut program, &path)?;

            // Symbols directly imported by root keep their unmangled names in the final program.
            let mut root_requested_by_module: HashMap<PathBuf, HashSet<String>> = HashMap::new();
            for (import_path, names) in &root_imports {
                root_requested_by_module
                    .entry(import_path.clone())
                    .or_default()
                    .extend(names.iter().cloned());
            }

            // Compute each module's own canonical symbol mapping (defined symbols -> final names).
            let mut canonical_own_symbols: HashMap<PathBuf, HashMap<String, String>> =
                HashMap::new();
            for module_path in &self.module_order {
                let module = &self.modules[module_path];
                let requested = root_requested_by_module.get(module_path);
                let own_map = build_own_symbol_map(&module.program, module.module_id, requested);
                canonical_own_symbols.insert(module_path.clone(), own_map);
            }

            // Merge each distinct module into root exactly once (eliminating diamond duplication).
            let module_order = std::mem::take(&mut self.module_order);
            for module_path in module_order {
                let module = self.modules.remove(&module_path).expect("loaded module");
                let mut symbol_map = canonical_own_symbols[&module_path].clone();
                for (dep_path, names) in &module.resolved_imports {
                    let dep_own = &canonical_own_symbols[dep_path];
                    for name in names {
                        if let Some(canonical) = dep_own.get(name) {
                            symbol_map.insert(name.clone(), canonical.clone());
                        }
                    }
                }
                merge_module(
                    &mut program,
                    &mut origins,
                    &module.program,
                    &module.origins,
                    &symbol_map,
                )?;
            }

            Ok(LoadedProgram { program, origins })
        })();
        self.loading.pop();
        result
    }

    fn resolve_module_graph(
        &mut self,
        program: &mut Program,
        source_path: &Path,
    ) -> Result<Vec<(PathBuf, Vec<String>)>, String> {
        let imports = std::mem::take(&mut program.imports);
        let base_dir = source_path.parent().unwrap_or_else(|| Path::new("."));
        let local_symbols = program_symbol_names(program);
        let mut imported_names = HashSet::new();
        let mut imports_by_path: Vec<(PathBuf, Vec<ImportDeclaration>)> = Vec::new();

        for import in imports {
            let import_path = canonical_path(&base_dir.join(&import.path))?;
            if let Some((_, grouped_imports)) = imports_by_path
                .iter_mut()
                .find(|(path, _)| *path == import_path)
            {
                grouped_imports.push(import);
            } else {
                imports_by_path.push((import_path, vec![import]));
            }
        }

        let mut resolved = Vec::with_capacity(imports_by_path.len());
        for (import_path, imports) in imports_by_path {
            self.ensure_module_loaded(&import_path)?;
            let module_program = &self.modules[&import_path].program;
            let mut requested = Vec::new();
            for import in &imports {
                validate_import(
                    module_program,
                    import,
                    &local_symbols,
                    &mut imported_names,
                )?;
                requested.extend(import.names.iter().cloned());
            }
            resolved.push((import_path, requested));
        }

        Ok(resolved)
    }

    fn ensure_module_loaded(&mut self, path: &Path) -> Result<(), String> {
        if self.modules.contains_key(path) {
            return Ok(());
        }

        self.begin_loading(path)?;
        let result = (|| {
            let module_id = self.next_module_id;
            self.next_module_id += 1;

            let (mut program, origins) = parse_file(path, false)?;
            let resolved_imports = self.resolve_module_graph(&mut program, path)?;
            self.modules.insert(
                path.to_path_buf(),
                ParsedModule {
                    program,
                    module_id,
                    origins,
                    resolved_imports,
                },
            );
            self.module_order.push(path.to_path_buf());
            Ok(())
        })();
        self.loading.pop();
        result
    }

    fn begin_loading(&mut self, path: &Path) -> Result<(), String> {
        if self.loading.iter().any(|loading| loading == path) {
            return Err(format!("Import cycle involving {}", path.display()));
        }
        self.loading.push(path.to_path_buf());
        Ok(())
    }
}

fn parse_file(path: &Path, require_main: bool) -> Result<(Program, ProgramOrigins), String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("Failed to read {:?}: {error}", path.display().to_string()))?;
    let mut sources = SourceMap::default();
    let source_id = sources.add(path.display().to_string(), source.clone());
    let tokens =
        lex_with_spans(&source, source_id).map_err(|diagnostic| diagnostic.render(&sources))?;
    let mut parser = Parser::new_spanned(tokens);
    let program = if require_main {
        parser
            .parse_program_with_diagnostics()
            .map_err(|diagnostic| diagnostic.render(&sources))?
    } else {
        parser
            .parse_library_with_diagnostics()
            .map_err(|diagnostic| diagnostic.render(&sources))?
    };
    let origins = parser.take_origins().with_sources(sources);
    Ok((program, origins))
}

fn validate_import(
    imported: &Program,
    import: &ImportDeclaration,
    local_symbols: &HashSet<String>,
    imported_names: &mut HashSet<String>,
) -> Result<(), String> {
    let exports: HashSet<&str> = imported.exports.iter().map(String::as_str).collect();
    for name in &import.names {
        if !exports.contains(name.as_str()) {
            return Err(format!(
                "Symbol {name:?} is not exported by {:?}",
                import.path
            ));
        }

        if local_symbols.contains(name) || !imported_names.insert(name.clone()) {
            return Err(format!(
                "Imported symbol {name:?} conflicts with an existing top-level symbol"
            ));
        }
    }

    Ok(())
}

fn merge_module(
    program: &mut Program,
    origins: &mut ProgramOrigins,
    imported: &Program,
    imported_origins: &ProgramOrigins,
    symbol_map: &HashMap<String, String>,
) -> Result<(), String> {
    origins.merge_label_origins(imported_origins, symbol_map);

    for declaration in &imported.data {
        let mut declaration = declaration.clone();
        declaration.name = rewrite_symbol_name(&declaration.name, symbol_map);
        for item in &mut declaration.items {
            match item {
                DataItem::Addr { target } | DataItem::Label { name: target } => {
                    *target = rewrite_symbol_name(target, symbol_map);
                }
                _ => {}
            }
        }
        program.data.push(declaration);
    }

    for declaration in &imported.memory {
        let mut declaration = declaration.clone();
        match &mut declaration {
            MemoryDeclaration::Aligned { declaration, .. } => {
                rewrite_memory_declaration_name(declaration, symbol_map);
            }
            MemoryDeclaration::Scalar { name, .. }
            | MemoryDeclaration::FloatScalar { name, .. }
            | MemoryDeclaration::Buffer { name, .. }
            | MemoryDeclaration::Array { name, .. }
            | MemoryDeclaration::Repeat { name, .. } => {
                *name = rewrite_symbol_name(name, symbol_map);
            }
        }
        rewrite_memory_declaration_symbols(&mut declaration, symbol_map);
        program.memory.push(declaration);
    }

    for label in &imported.labels {
        let mut label = label.clone();
        label.name = rewrite_symbol_name(&label.name, symbol_map);
        for instruction in &mut label.instructions {
            rewrite_instruction_symbols(instruction, symbol_map);
        }
        merge_label(program, label)?;
    }

    Ok(())
}

fn merge_label(program: &mut Program, label: Label) -> Result<(), String> {
    if label.external {
        if let Some(existing) = program
            .labels
            .iter_mut()
            .find(|existing| existing.external && existing.name == label.name)
        {
            if existing.contract != label.contract {
                return Err(format!(
                    "Extern function {:?} has mismatched contracts",
                    label.name
                ));
            }
            if !existing.instructions.is_empty() && !label.instructions.is_empty() {
                return Err(format!(
                    "Extern function {:?} has more than one body",
                    label.name
                ));
            }
            if existing.instructions.is_empty() {
                existing.instructions = label.instructions;
            }
            return Ok(());
        }
    }
    program.labels.push(label);
    Ok(())
}

fn build_own_symbol_map(
    imported: &Program,
    module_id: usize,
    root_requested: Option<&HashSet<String>>,
) -> HashMap<String, String> {
    let exports: HashSet<&str> = imported.exports.iter().map(String::as_str).collect();
    let is_root_exported = |name: &str| {
        exports.contains(name)
            && root_requested.is_some_and(|requested| requested.contains(name))
    };
    let mut symbol_map = HashMap::new();

    for label in &imported.labels {
        if label.external || is_root_exported(&label.name) {
            symbol_map.insert(label.name.clone(), label.name.clone());
        } else {
            symbol_map.insert(
                label.name.clone(),
                private_import_name(module_id, &label.name),
            );
        }
    }

    for declaration in &imported.data {
        let exported = is_root_exported(&declaration.name);
        symbol_map.insert(
            declaration.name.clone(),
            if exported {
                declaration.name.clone()
            } else {
                private_import_name(module_id, &declaration.name)
            },
        );
        for item in &declaration.items {
            if let DataItem::Label { name } = item {
                symbol_map.insert(name.clone(), private_import_name(module_id, name));
            }
        }
    }

    for declaration in &imported.memory {
        let name = memory_declaration_name(declaration);
        let exported = is_root_exported(name);
        symbol_map.insert(
            name.clone(),
            if exported {
                name.clone()
            } else {
                private_import_name(module_id, name)
            },
        );
    }

    symbol_map
}

fn program_symbol_names(program: &Program) -> HashSet<String> {
    let mut symbols = HashSet::new();
    symbols.extend(program.labels.iter().map(|label| label.name.clone()));
    symbols.extend(program.data.iter().flat_map(|declaration| {
        std::iter::once(declaration.name.clone()).chain(declaration.items.iter().filter_map(
            |item| match item {
                DataItem::Label { name } => Some(name.clone()),
                _ => None,
            },
        ))
    }));
    symbols.extend(
        program
            .memory
            .iter()
            .map(|declaration| memory_declaration_name(declaration).clone()),
    );
    symbols
}

fn rewrite_memory_declaration_symbols(
    declaration: &mut MemoryDeclaration,
    symbol_map: &HashMap<String, String>,
) {
    match declaration {
        MemoryDeclaration::Aligned { declaration, .. } => {
            rewrite_memory_declaration_symbols(declaration, symbol_map)
        }
        MemoryDeclaration::Array { values, .. } => {
            for value in values {
                rewrite_memory_value_symbols(value, symbol_map);
            }
        }
        MemoryDeclaration::Repeat { value, .. } => rewrite_memory_value_symbols(value, symbol_map),
        _ => {}
    }
}

fn memory_declaration_name(declaration: &MemoryDeclaration) -> &String {
    match declaration {
        MemoryDeclaration::Aligned { declaration, .. } => memory_declaration_name(declaration),
        MemoryDeclaration::Scalar { name, .. }
        | MemoryDeclaration::FloatScalar { name, .. }
        | MemoryDeclaration::Buffer { name, .. }
        | MemoryDeclaration::Array { name, .. }
        | MemoryDeclaration::Repeat { name, .. } => name,
    }
}

fn rewrite_memory_declaration_name(
    declaration: &mut MemoryDeclaration,
    symbols: &HashMap<String, String>,
) {
    match declaration {
        MemoryDeclaration::Aligned { declaration, .. } => {
            rewrite_memory_declaration_name(declaration, symbols)
        }
        MemoryDeclaration::Scalar { name, .. }
        | MemoryDeclaration::FloatScalar { name, .. }
        | MemoryDeclaration::Buffer { name, .. }
        | MemoryDeclaration::Array { name, .. }
        | MemoryDeclaration::Repeat { name, .. } => {
            *name = rewrite_symbol_name(name, symbols);
        }
    }
}

fn rewrite_memory_value_symbols(value: &mut MemoryValue, symbol_map: &HashMap<String, String>) {
    if let MemoryValue::Addr { target } = value {
        *target = rewrite_symbol_name(target, symbol_map);
    }
}

fn rewrite_instruction_symbols(
    instruction: &mut Instruction,
    symbol_map: &HashMap<String, String>,
) {
    match instruction {
        Instruction::Call {
            target: ControlTarget::Label(target),
        }
        | Instruction::Jmp {
            target: ControlTarget::Label(target),
            ..
        } => *target = rewrite_symbol_name(target, symbol_map),
        Instruction::Label { name } => {
            *name = rewrite_symbol_name(name, symbol_map);
        }
        _ => {}
    }

    instruction.visit_operands_mut(|operand| rewrite_operand_symbols(operand, symbol_map));
}

fn rewrite_operand_symbols(operand: &mut Operand, symbol_map: &HashMap<String, String>) {
    match operand {
        Operand::AddressOf(address) | Operand::Dereference { address, .. } => {
            rewrite_address_term(&mut address.first, symbol_map);
            for (_, term) in &mut address.rest {
                rewrite_address_term(term, symbol_map);
            }
        }
        Operand::Converted { operand, .. } | Operand::Cast { operand, .. } => {
            rewrite_operand_symbols(operand, symbol_map)
        }
        Operand::Ident(name) | Operand::Pointer(name) | Operand::StringProperty { name, .. } => {
            *name = rewrite_symbol_name(name, symbol_map);
        }
        _ => {}
    }
}

fn rewrite_address_term(term: &mut AddressTerm, symbol_map: &HashMap<String, String>) {
    if let AddressTerm::Ident(name) = term {
        *name = rewrite_symbol_name(name, symbol_map);
    }
}

fn rewrite_symbol_name(name: &str, symbol_map: &HashMap<String, String>) -> String {
    if let Some(mapped) = symbol_map.get(name) {
        return mapped.clone();
    }

    if let Some(rest) = name.strip_prefix(".L.") {
        if let Some((owner, suffix)) = rest.split_once('.') {
            if let Some(mapped_owner) = symbol_map.get(owner) {
                return format!(".L.{mapped_owner}.{suffix}");
            }
        }
    }

    name.to_string()
}

fn private_import_name(module_id: usize, name: &str) -> String {
    format!("__import_{module_id}_{name}")
}

fn canonical_path(path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path)
        .map_err(|error| format!("Failed to read {:?}: {error}", path.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "subsea-imports-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn diamond_imports_deduplicate_shared_module_and_storage() {
        let dir = temp_dir("diamond");
        fs::write(
            dir.join("shared.ss"),
            "export buf counter:u64 = 0\nexport bump: {\n  rax = [counter]\n  rax = rax + 1\n  [counter] = rax\n  ret\n}\n",
        )
        .unwrap();
        fs::write(
            dir.join("left.ss"),
            "import bump from \"shared.ss\"\nexport call_left: {\n  call bump\n  ret\n}\n",
        )
        .unwrap();
        fs::write(
            dir.join("right.ss"),
            "import bump from \"shared.ss\"\nexport call_right: {\n  call bump\n  ret\n}\n",
        )
        .unwrap();
        let main_path = dir.join("main.ss");
        fs::write(
            &main_path,
            "import call_left from \"left.ss\"\nimport call_right from \"right.ss\"\nmain: {\n  call call_left\n  call call_right\n  linux.exit 0\n}\n",
        )
        .unwrap();

        let loaded = load_program_with_origins_options(&main_path, true).unwrap();
        let _ = fs::remove_dir_all(&dir);

        // shared.ss defines 1 buf ("counter") and 1 function ("bump") -> emitted once!
        assert_eq!(loaded.program.memory.len(), 1);
        let bump_count = loaded
            .program
            .labels
            .iter()
            .filter(|label| label.name.ends_with("bump"))
            .count();
        assert_eq!(bump_count, 1);
    }

    #[test]
    fn imported_module_preserves_unmangled_extern_symbol_name() {
        let dir = temp_dir("extern");
        fs::write(
            dir.join("wrapper.ss"),
            "extern c_helper: (rdi:u64) -> rax:u64\nexport run_wrapper: {\n  call c_helper\n  ret\n}\n",
        )
        .unwrap();
        let main_path = dir.join("main.ss");
        fs::write(
            &main_path,
            "import run_wrapper from \"wrapper.ss\"\nmain: {\n  call run_wrapper\n  linux.exit 0\n}\n",
        )
        .unwrap();

        let loaded = load_program_with_origins_options(&main_path, true).unwrap();
        let _ = fs::remove_dir_all(&dir);

        assert!(loaded
            .program
            .labels
            .iter()
            .any(|label| label.external && label.name == "c_helper"));
    }
}
