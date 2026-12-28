# Docs

## Architecture

The core compiler is based on the [**query-based architecture**](https://ollef.github.io/blog/posts/query-based-compilers.html). Every stage is a set of queries, computed the first time something needs them and cached afterwards:

```mermaid
flowchart TD
    subgraph inputs [Inputs]
        SourceFileKey
        ModuleMap
    end

    subgraph syntax [Syntax]
        tokens_and_diagnostics_of
        tokens_of
        cst_and_diagnostics_of
        cst_of
    end

    subgraph collect [Collecting]
        top_level_definitions_of
        block_definitions_of
        imports_of
        module_of
    end

    subgraph definition [Per definition: a function or a constant]
        signature_hir_and_ranges_of["signature::hir_and_ranges_of"]
        signature_hir_of["signature::hir_of"]
        signature_type_of["signature::type_of"]
        body_hir_and_ranges_of["body::hir_and_ranges_of"]
        body_hir_of["body::hir_of"]
        scopes_of
        body_semantics_of["body::semantics_of"]
        mir_signature_of
        mir_body_of
    end

    SourceFileKey --> tokens_and_diagnostics_of --> tokens_of --> cst_and_diagnostics_of --> cst_of

    cst_of --> top_level_definitions_of
    cst_of --> block_definitions_of
    cst_of --> imports_of

    ModuleMap --> module_of
    imports_of --> module_of

    cst_of --> signature_hir_and_ranges_of --> signature_hir_of --> signature_type_of
    cst_of --> body_hir_and_ranges_of --> body_hir_of --> scopes_of

    body_hir_of & scopes_of & signature_type_of -.-> body_semantics_of
    top_level_definitions_of & block_definitions_of & module_of -.-> body_semantics_of

    signature_type_of --> mir_signature_of
    body_hir_of & signature_type_of & body_semantics_of --> mir_body_of
```

1. [Lexical Analysis](architecture/lexical-analysis.md): source text to tokens 
2. [Syntactic Analysis](architecture/syntactic-analysis.md): tokens to concrete syntax trees
3. [Semantic Analysis](architecture/semantic-analysis.md): concrete syntax trees to a typed high-level intermediate representation
4. [MIR Construction](architecture/mir-construction.md): typed high-level intermediate representation to a mid-level intermediate representation (control-flow graph in SSA form)
5. [Code Generation](architecture/code-generation.md): mid-level intermediate representation to LLVM IR

## Testing

See [Testing](testing.md).

## Style

See [Style Guide](style-guide.md).
