# Testing

Following [matklad's testing philosophy](https://matklad.github.io/2021/05/31/how-to-test.html), blueberry is tested mainly with **integrated snapshot tests**. A compiler is a pure, self-contained function (source in, structured output out), so snapshot tests suit it well.

Each test feeds a `.bb` source file through the full pipeline up to some stage, snapshots the output, and compares it against a saved baseline. The tests exercise features through source code and never touch internal APIs, so refactoring the internals doesn't break them. Adding a test case means adding a `.bb` file.

Property-based tests are kept for isolated algorithmic code (e.g., the `HandleList` and the `InferenceTable`).

## Property-Based Testing

To [property-based test](https://tigerbeetle.com/blog/2025-04-23-swarm-testing-data-structures/),

## Snapshot Testing

To [snapshot test](https://www.cs.cornell.edu/~asampson/blog/turnt.html), blueberry uses [insta](https://github.com/mitsuhiko/insta). Each compiler stage has one test that globs over every `.bb` file in its `snapshot_inputs/` directory, runs the pipeline on each, and snapshots the result.

1. Create a blueberry file `.bb` in `<stage>/snapshot_inputs/`.

2. Add the following at the bottom of what you want to test (usually the compiler stage's state director):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::lexical_analysis::tokenizer::Tokenizer;
    use crate::core::syntactic_analysis::cst::cst_assembler::CstAssembler;
    use std::fs;

    #[test]
    fn test_STATE_MANAGER_output() {
        insta::glob!("snapshot_inputs/**/*.bb", |path| {
            let input = fs::read_to_string(path).unwrap();
            let (tokens, _diagnostics) = Tokenizer::new(&input).tokenize();

            let (sink, diagnostics) = Parser::new(&tokens).parse();
            let (cst, diagnostics) = CstAssembler::new(&input, &tokens, sink, diagnostics).assemble();


            // ...

            insta::assert_snapshot!(dump);
        })
    }
}
```

3. Run the test. It fails the first time, because no snapshot exists yet.

4. Review the snapshot with `cargo insta review`, and accept it if the output looks right.

5. Commit the `.snap` file. From then on, the test catches any change to that output.

## Checking LLVM IR

Code generation has snapshot tests like the other stages, in `src/batch/code_generation/snapshot_inputs/`. The files in its subdirectories are only there to be imported. LLVM prints the module as text, so there's no dumper.

LLVM's **verifier** checks that IR is well formed, e.g., that every block ends in a terminator and that every phi node lists exactly the blocks that jump to it. The snapshot test runs it on every module with `module.verify()`. It can't tell whether the IR computes the right answer, so read a new snapshot before accepting it.

To look at another file by hand, print its MIR and LLVM IR:

```sh
cargo run -q -- check --path add.bb --emit mir,llvm-ir
```

To verify it, save the LLVM IR to a file, without the MIR or the `Compiled ...` line that the compiler prints at the end, and pass it to `opt`, LLVM's command-line optimizer:

```sh
opt -passes=verify -disable-output add.ll
```

It prints nothing if the IR is valid.
