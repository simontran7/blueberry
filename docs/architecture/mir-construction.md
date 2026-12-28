# MIR Construction

MIR construction lowers each definition's typed HIR into MIR. It runs after type checking, so every expression it sees already has a type.

## MIR

A **mid-level intermediate representation (MIR)** sits between the HIR and LLVM IR. It keeps information that disappears at the LLVM IR level, such as source types (`Ty`) and direct references to definitions (`FunctionKey`, `ConstantKey`). We could lower the HIR straight to LLVM IR, but we'd still have to build the CFG along the way. Without an IR of our own, some facts have nowhere to live in LLVM IR, like "this value is a `Bool`", "this jump came from a `break`", or "this instruction came from this HIR expression" (MIR's `instruction_sources`). Other facts may survive, but only indirectly, so you have to reverse-engineer them (e.g., parsing a type's name out of the LLVM IR and looking it up again in the type interner, or parsing debug info). Generic code would also have to be checked once per instantiation, where an MIR lets us check it once.

Blueberry builds one MIR per definition, i.e., per function or constant (a constant is treated as a function with no parameters). Like the HIR, it's split into a signature and a body, each computed by its own query:
- `mir_signature_of` gives a `MirSignature` struct: the parameter types (with zero-sized ones dropped) and the return type
- `mir_body_of` gives a `MirBody` struct: the CFG (see [The Control-Flow Graph](#the-control-flow-graph))

```rust
pub(crate) struct MirSignature<'db> {
    parameter_types: Box<[Ty<'db>]>,
    return_type: Ty<'db>,
}
```

If a definition's signature or body has errors, semantic analysis has already reported them, and `mir_body_of` returns `Err(MirLowerError::HasErrors)` without lowering anything. And so, the lowerer only ever sees error-free HIR.

### Basic Blocks

A **basic block** is a maximal straight-line sequence of instructions such that:
- control enters only at its first instruction (i.e., no jumps _into_ the middle of the block)
- control leaves only after its last instruction (i.e., no jumps _out of_ the middle of the block)

The last instruction is the block's **terminator**, which says where control goes next. There are four kinds of terminators: `Jump`, `ConditionalBranch`, `Return` and `Unreachable`. Every other instruction (`Binary`, `Call`, `IntegerLiteral`, ...) computes its results, then control moves on to the next instruction.

> [!NOTE]
> If any instruction of a basic block executes, then all of its instructions execute.

In blueberry, a block is represented as a `Block` struct, which holds its instructions in order, along with its parameters (see [Static Single Assignment Form](#static-single-assignment-form)):

```rust
pub(crate) struct Block {
    parameter_handles: HandleArrayList<SsaValueHandle>,
    instruction_handles: Vec<InstructionHandle>,
}
```

The instruction list is a plain `Vec`. Each block has only one, it's usually long, and it grows with every emitted instruction, which a `Vec` does cheaply.

### The Control-Flow Graph

A function's body is a **control-flow graph (CFG)**. Its vertices are basic blocks, and its directed edges are the possible transfers of control between them.

```text
         [entry]
            |
            v
        [block A]   <- ConditionalBranch
         /     \
        v       v
    [block B]  [block C]
        \       /
         v     v
        [block D]   <- merge point
```

For any block, the blocks that jump to it are its **predecessors**, and the blocks it can jump to are its **successors**. A block with two or more predecessors is a **merge point**. The first block is the **entry block**. It has no predecessors, and its parameters (see below) are the function's parameters.

In blueberry, a function's CFG is represented as a `MirBody` struct:

```rust
pub(crate) struct MirBody<'db> {
    values: HandleMap<SsaValueHandle, SsaValue<'db>>,
    instructions: HandleMap<InstructionHandle, Instruction<'db>>,
    instruction_results: SideHandleMap<InstructionHandle, HandleArrayList<SsaValueHandle>>,
    instruction_blocks: SideHandleMap<InstructionHandle, BlockHandle>,
    instruction_sources: SideHandleMap<InstructionHandle, nodes::ExpressionHandle>,
    blocks: HandleMap<BlockHandle, Block>,
    block_order: Vec<BlockHandle>,
    suballocator: HandleArrayListAllocator<SsaValueHandle>,
}
```

It keeps blocks, instructions and values in `HandleMap`s, and refers to each one by a 4-byte handle (`BlockHandle`, `InstructionHandle` or `SsaValueHandle`). The edges aren't stored separately, since each block's terminator already holds the handles of the blocks it jumps to. Side tables keyed by `InstructionHandle` record each instruction's results, its block, and the HIR expression it was lowered from, which diagnostics and debug info point at.

To read a node, call `body.block(handle)` (or `instruction`, or `value`). It returns a view, which is a short-lived struct holding the handle and a reference to the body, with methods for reading the node.

The lowerer often creates a block well before it fills it (e.g., a loop's exit block has to exist before the `break`s that jump to it are lowered). `block_order` records the order blocks are laid out in, which can differ from the order they were created in.

### Static Single Assignment Form

In **static single assignment (SSA) form**, every value is assigned exactly once. A source variable assigned several times becomes several values, one per assignment. Take this function from `snapshot_inputs/if.bb`:

```
func without_else(c: Bool) -> I32 {
    let mut x = 1;
    if c {
        x = 2;
    }
    x
}
```

`x = 1` and `x = 2` become two values, `v1` and `v2`. Each value has exactly one definition, so a pass can look up where a value came from without following control flow.

In blueberry, a value is represented as an `SsaValue` struct, which holds the value's type and an `SsaValueOrigin` recording its one definition.

```rust
pub(crate) struct SsaValue<'db> {
    ty: Ty<'db>,
    alias_target_handle: Option<SsaValueHandle>,
    origin: SsaValueOrigin,
}

pub(crate) enum SsaValueOrigin {
    InstructionResult(InstructionHandle, u16),
    Parameter(BlockHandle, u16),
}
```

`v1` and `v2` are both instruction results, `SsaValueOrigin::InstructionResult(instruction, index)`, where `index` says which of the instruction's results the value is (here, the only result of an `IntegerLiteral`). The `alias_target_handle` field is covered below, after block parameters.

The trouble starts at merge points. The final `x` is `v1` if the `if` was skipped and `v2` if it was taken, and no single assignment says which. The classical fix is a **phi node** at the merge point, `v3 = phi(v1, v2)`, which picks the operand of whichever predecessor ran. Every other instruction computes its results from its operands, but a phi node's result depends on which block jumped to it. So phi nodes have to sit at the top of their block, and every pass has to handle them as a special case.

Blueberry uses **block parameters** in place of phi nodes. A block declares parameters, like a function, and every jump to it passes one **block argument** per parameter, like a call. Here is `without_else` in MIR, from its snapshot:

```text
func without_else(Bool) -> I32 {
block0(v0: Bool):
    v1 = integer 1
    conditional_branch v0, block1, block2(v1)

block1:
    v2 = integer 2
    jump block2(v2)

block2(v3: I32):
    return v3
}
```

`v3` is the merged `x`. `block1` passes `v2`, and the `false` edge of the `ConditionalBranch` passes `v1`. What would have been the phi node's operands now sit on the predecessors' terminators, and `v3` is an ordinary value defined on entry to `block2`.

In blueberry, a block parameter is the other kind of definition. `SsaValueOrigin::Parameter(block, index)` is the `index`-th parameter of a block. `v3` is `Parameter(block2, 0)`, and `v0`, the function's parameter `c`, is `Parameter(block0, 0)`. Every value comes from one of these two places.

Values often come in lists, such as a block's parameters, a terminator's block arguments, a call's arguments, or an instruction's results. Every such list is a `HandleArrayList`, a 4-byte `Copy` handle into the one `HandleArrayListAllocator` the body owns (its `suballocator`). A body has many of these lists and most hold zero to three values, so giving each a `Vec` (24 bytes plus a heap allocation) would take more memory than the values themselves.

A value can also be an alias of another value, which its `alias_target_handle` points to. SSA construction turns block parameters it finds trivial into aliases (see [SSA Construction](#ssa-construction)), and once the body is lowered, `flush_aliases()` replaces every use of an alias with the value it points to. In the dump, `v4 -> v0` means `v4` is an alias of `v0`.

## HIR Lowering

**Lowering** translates a program from a higher-level IR into a lower-level one. HIR lowering turns a body's HIR, a tree, into its MIR, a CFG in SSA form. That means solving two mismatches between them. The first is nesting. The HIR is a tree, and the MIR is flat, a list of blocks that are each a flat list of instructions. Lowering flattens two kinds of nesting. Nested values become a sequence of instructions in the current block. The lowerer walks the tree recursively, mostly in **post-order**, so a child is lowered before its parent, because an instruction's operands have to exist before it does. `x + 1` becomes `integer 1`, then an `add` that uses it. Nested control flow becomes separate blocks. Since control flow ends the current block, the lowerer emits a terminator, and the block is done, since a block can only jump at its end. Specifically, `return` ends it with a `Return`, `break` and `continue` with a `Jump` to their loop's exit or body block, `if`, `and` and `or` with a `ConditionalBranch`, and `loop` with a `Jump` into its body block. `if`, `and`, `or` and `loop` then create new blocks for their parts, and lowering carries on in one of them (see the sections below). The second is variables. In the HIR, a local is a binding that can be assigned many times, but in SSA every value is assigned once. So a binding isn't a value. It's a name that points at a different value at different points in the program. This means that the lowerer has to replace every read of a binding with the value the binding points to at that point, and the binding itself never makes it into the MIR. To do that, for each `let` or assignment, the lowerer lowers the right-hand side to a value, then records that value as the binding's current one (`write_variable`). For each read of the binding, it looks up the binding's current value (`read_variable`). Within one block, that's a lookup. In a block that never assigned the binding, such as the merge block after an `if`, the value has to be found in the block's predecessors, and merged with a block parameter if they disagree (see [SSA Construction](#ssa-construction)).

In blueberry, the lowerer is the `HirBodyLowerer` struct, and one is created for each body:

```rust
pub(crate) struct HirBodyLowerer<'a, 'db> {
    db: &'db dyn crate::Db,
    hir: &'a nodes::Body<'db>,
    semantics: &'a BodySemantics<'db>,
    builder: MirBodyBuilder<'db>,
    loop_frames: Vec<LoopFrame>,
}
```

- `hir` is the HIR it walks
- `semantics` is what type checking found out about that body, and the lowerer asks it for each expression's and binding's type (`expression_type`, `local_binding_type`) and for what each path refers to (`path_resolution`), such as which local a variable names or which function a call calls. 
- `db` is the salsa database, which questions about a `Ty` go through (e.g., `ty.is_zero_sized(db)`)
- It writes its output into `builder`
- `loop_frames` tracks the loops it's inside (see [Loops](#loops)).

The lowerer's main method is `lower()`, which creates the entry block and turns each parameter into one of its block parameters, skipping zero-sized ones. Then, it lowers the body's root expression and returns that expression's value, unless the body diverged (e.g., ended in a `return`).

The `MirBodyBuilder` knows the current block, and panics if an instruction is added after the block's terminator. It also implements `SsaConstruction`. Its `current_values` map holds each binding's current value in each block, i.e., the value most recently written to that binding in that block, as of how far the lowerer has walked. It changes as the walk goes on, so the same binding can have different current values at different reads. `write_variable` overwrites that entry, and `read_variable` looks it up, searching the block's predecessors when the block has none (see [SSA Construction](#ssa-construction)). When lowering finishes, the builder calls `flush_aliases()` on the `MirBody`.

Lowering an expression returns a `Lowered`:

```rust
/// Control flow ended while lowering an expression, so the code after it never runs.
struct Diverged;

/// The value an expression lowered to, or `None` if it's zero-sized.
type Lowered = Result<Option<SsaValueHandle>, Diverged>;
```

- `Ok(Some(value))` is the usual case.
- `Ok(None)` means that the expression is zero-sized (e.g., `()`, or `((), ())`). Its type has only one possible value, so there's nothing to compute, store or pass around, and the MIR leaves it out. Lowering carries on after it.
- `Err(Diverged)` means that control never gets past the expression (e.g., `return`, `break`, or anything of type `Bottom`, which has no values), so the current block already ends in a terminator. Most callers pass it up with `?`, which skips the code that can never run. An `if`, `and` or `or` doesn't pass up a branch's `Diverged`, because the other branch may still reach the merge block, and neither does a `loop` for its body, because a `break` may still reach the exit block.

### `if`

The condition's block ends in a `ConditionalBranch`. Each branch then jumps to a merge block, and if the `if` produces a value, the jump passes it as a block argument.

```text
                [condition block]
       cond. branch /        \
                   /          \
          [then block]   [else block]
               \               /
           jump \             / jump
                [merge block]
```

Without an `else`, the false edge goes straight to the merge block:

```text
                [condition block]
       cond. branch /        \
                   /          \
          [then block]        /  cond. branch
               \             /
           jump \           /
                [merge block]
```

### `and` and `or`

`lhs and rhs` lowers like `if lhs { rhs } else { lhs }`, and `lhs or rhs` like `if lhs { lhs } else { rhs }`. The right-hand side gets its own block, so it only runs when the left-hand side doesn't already decide the result.

```text
             [lhs block]
cond. branch /        \
            /          \
     [rhs block]       /  cond. branch
          \           /
      jump \         /
          [merge block]
```

### Loops

A loop's body block is also its header. Control enters it from the block before the loop, and comes back to it at the end of every iteration through the **back-edge**. A `break` jumps to the exit block and passes the loop's value as a block argument. A `continue` jumps back to the body block.

```text
[pre-loop block]
               |
             jump
               v
        [body block] <---------+
          |          \         |
     (break; N times)  \    back-edge
          |              \     |
          v                +---+
     [exit block]
```

A `break` or `continue` can sit deep inside the body, far from the loop that owns it, so the lowerer keeps a stack of `LoopFrame`s (its `loop_frames`), with one frame per loop it's inside:

```rust
struct LoopFrame {
    /// the block `continue` jumps to
    header_handle: BlockHandle,
    /// the block `break` jumps to. Also carries the break value as a block parameter.
    exit_handle: BlockHandle,
    /// whether any `break` jumps to the exit block. If none does, the exit block is never
    /// added, and the loop produces no value.
    exit_is_reachable: bool,
}
```

`break` and `continue` always read the top frame, which belongs to the innermost loop. If no `break` ever jumps to the exit block, nothing can reach it, so the lowerer never adds it and the loop produces no value.

AST lowering already desugars `while condition { body }` into `loop { if condition { body } else { break } }`, so MIR construction never sees a `while`.

### SSA Construction

The [original SSA construction algorithm](https://dl.acm.org/doi/pdf/10.1145/75277.75280), by Cytron et al., takes a CFG as input and works in three steps:
1. Compute for every block $X$ in the CFG its **dominance frontier** $DF$. A dominance frontier is the set of all blocks $Y$ where $X$ dominates one of its predecessors, _but_ $X$ does _not_ dominate $Y$. 

In the following CFG, for instance, $DF(B) = {D}$ (i.e., the dominance frontier of block $B$ is only $D$) since $D$'s predecessor $E$ is dominated by $B$, yet $B$ does not dominate $D$ since there's a path to $D$ from $C$.

```text
   / \
  B   C
  |   |
  E   |
   \ /
    D
```

2. For each variable, find every block that assigns it, take the union of those blocks' dominance frontiers, and put a phi node in each block of that union. Every block in a dominance frontier is a merge point, so this is where phi nodes go.

> [!NOTE]
> Facts about dominance
> - A block $A$ dominates a block $B$ if every path from the entry block of the CFG to block $B$ passes through block $A$. A block $A$ strictly dominates a block $B$ if the block $A$ dominates block $B$ and $A \neq B$
> - Every block dominates (but does not strictly dominate) itself.

3. Rename variables so that each one is assigned only once.

Cytron et al.'s algorithm pays two costs before it places a single phi node: the AST must already be lowered to a CFG, and the dominance frontier (usually along with the dominator tree) must be computed for the _entire_ CFG upfront, however few variables need phi nodes.

[Braun et al.'s algorithm](https://link.springer.com/chapter/10.1007/978-3-642-37051-9_6) avoids both. It lowers straight from the typed IR to SSA and skips the dominance frontier analysis, placing phi nodes lazily through recursion. To find a variable's value in a block:
- Base case, **local value numbering**: if the variable was already assigned earlier in the same block, reuse that value. Only one path led to that assignment, the one we're already on. These per-block values are what `current_values` stores (Braun et al. call this map `currentDef`).
- Recursive step, **global value numbering**: if the block has no definition for the variable, look for one in its predecessors. What happens depends on whether the block is sealed and how many predecessors it has:
    - If it's unsealed (not all of its predecessors are known yet), create an empty phi node for the block as a placeholder.
    - If it's sealed with a single predecessor, create no phi node, and ask that predecessor recursively. There's only one path into the block, so there's nothing to merge.
    - If it's sealed with several predecessors, first create an empty phi node for the block and record it as the variable's current definition there. A reentrant lookup for the same block then finds the placeholder instead of recursing forever. Then recurse into every predecessor and ask each for its value.
        - If every predecessor gives the same value, no phi node is needed, and that value is the answer.
        - If the predecessors disagree, the block is a real merge point. The placeholder's operands are filled in, one per predecessor, each matched to its edge, and the phi node's result is the answer.
        - Then check whether the phi node is _trivial_, meaning that once filled in, its operands are all the same value (ignoring any operand that points back to the phi node itself), so it merges nothing. A trivial phi node is removed, and every use of it is replaced with that value. A phi node whose only operands are itself is trivial too. No predecessor can reach it, so it's either in unreachable code or in the entry block, which has no predecessors. There's nothing sensible to substitute, so an explicit **undefined** value takes its place wherever it was used.

> [!NOTE]
> The caller seals blocks explicitly (`create_block`, then later `seal_block`), as soon as a block's set of predecessors is final. Most blocks know their predecessors upfront and are sealed right away. A loop header doesn't, because its back-edge doesn't exist until the whole body is lowered, so it's sealed after that.

> [!NOTE]
> Filling in operands and then checking triviality is only cheap for classical phi nodes, whose operands live on the phi node itself. With **block parameters**, the operands live on each predecessor's jump or branch as block arguments. If they're filled in before the triviality check and the parameter turns out trivial, the block's parameter count no longer matches its predecessors' argument counts, and the argument has to be stripped back out of every predecessor. Cranelift avoids this by checking triviality first and writing the arguments only once it knows the parameter survives, so it never has to remove block arguments.

> [!NOTE]
> Removing trivial phi nodes has to be _recursive_, because other phi nodes may have the removed one as an operand. Once that operand is rewritten to the common value $v$, their operand lists change too, which can make _them_ trivial, so the check has to cascade to every user of the removed phi. This code skips that. It only **aliases** trivial block parameters, then rewrites them all at once at the end of construction (`flush_aliases()`).

Consider the following blueberry source program:

```
let x = ...;
while ... {
    if ... {    
        x = ...;
    }   
}
println(x);
```

Braun et al.'s algorithm builds its SSA form as follows, assuming the loop is constructed before `x` is read:

1. `let x = ...;` and `x = ...;` are both simple assignments. We record `let x = ...;` as `v0`, and the `x = ...;` inside the `if` as `v1`.

<img src="images/step-1-state.png" width="350">

2. The block of `println(x);` has no local definition of `x`, so we recurse into its single predecessor, block $B$, asking for the definition of `x`. This is the single-predecessor fast path.

3. Block $B$ has no local definition of `x` either, but it has two predecessors: block $A$ (entering the loop the first time) and block $F$ (coming back around after an iteration). That makes it a merge point, so we create an empty phi node $v2$ for block $B$, and immediately register $v2$ as block $B$'s current definition of `x`. Then we recurse into block $B$'s two predecessors to fill in $v2$'s operands.

<img src="images/step-3-state.png" width="350">

4. Block $A$ has a local definition of `x`, $v0$ (from step 1), and returns it as $v2$'s first operand. Block $F$ has no local definition of `x`, but it has two predecessors, blocks $D$ and $E$, so it's also a merge point. We create an empty phi node $v3$, register it as block $F$'s definition of `x`, and recurse into blocks $D$ and $E$.

<img src="images/step-4-state.png" width="350">

5. Block $D$ has a local definition of `x`, $v1$ (from step 1), which we return as $v3$'s first operand. Block $E$ has no local definition of `x`, but it has only one predecessor, block $C$, so we recurse into block $C$ without creating a phi node.

<img src="images/step-5-state.png" width="350">

6. Block $C$ has no local definition of `x` either, and its one predecessor is block $B$, so we recurse again, still without a phi node.
7. Block $B$ now has a definition of `x`, the phi node $v2$ from step 3. Without that placeholder, we would go down the same path again and recurse forever. $v2$ is returned back through three frames to the one from step 4, where it becomes $v3$'s second operand.

<img src="images/step-7-state.png" width="350">

8. The frame from step 4 returns $v3$, now a filled phi node with operands $v1$ and $v2$, as the second operand of $v2$ from step 3.

<img src="images/step-8-state.png" width="350">

9. Block $B$'s phi node $v2$ is now complete, with $v0$ as its first operand and $v3$ as its second.

> [!NOTE]
> Braun et al.'s algorithm doesn't build a dominance frontier, so any later pass that needs one (e.g., loop-invariant code motion, contification) has to compute it separately, at about the same cost Cytron et al.'s algorithm pays upfront.

> [!NOTE]
> Since Braun et al.'s algorithm builds values one at a time, it can also run local optimizations during construction, such as constant folding, copy propagation and common subexpression elimination.




