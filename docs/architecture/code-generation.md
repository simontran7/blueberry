# Code Generation

Code generation lowers each definition's MIR into LLVM IR. LLVM then optimizes that IR and turns it into machine code. It only runs on programs without errors.

## LLVM IR

**LLVM IR** is the language LLVM takes as input. It's close to assembly, but it's typed, works on any machine, and has an unlimited supply of values instead of a fixed set of registers. Like the MIR, it's a CFG in SSA form, so most of the MIR maps to it directly:

| MIR | LLVM IR |
| --- | --- |
| definition | function |
| `Ty` | LLVM type |
| basic block | one or more basic blocks |
| instruction | one or more instructions |
| parameter of the entry block | function parameter |
| parameter of any other block | phi node |

Names starting with `@` are global (e.g., functions), and names starting with `%` are local to a function. 

**Example** (in `math.bb`):

```
func is_one(x: I32) -> Bool {
    x == 1
}
```

Here is its MIR, then its LLVM IR:

```text
func is_one(I32) -> Bool {
block0(v0: I32):
    v1 = integer 1
    v2 = eq v0, v1
    return v2
}
```

```llvm
define i1 @math.is_one(i32 %0) {
block0:
  %compare = icmp eq i32 %0, 1
  ret i1 %compare
}
```

`v0` became `%0` and `v2` became `%compare`. `v1` has no instruction of its own, because an LLVM constant is written directly where it's used.

### Context, Module and Builder

We write LLVM IR through [inkwell](https://github.com/TheDan64/inkwell), a Rust wrapper around LLVM's C API. 

The **context** owns LLVM's types and constants. It keeps one copy of each type, so asking for `i32` twice gives the same `i32`. Everything we create borrows from the context, which is what the `'ctx` lifetime in `Module<'ctx>` or `IntValue<'ctx>` means. `driver.rs` creates it, because it has to outlive the module that the lowerer returns.

A **module** is one unit of LLVM IR, and holds functions. We create one for the whole program, i.e., the root file and every file it imports, and name it after the root file. It's the result of code generation, and can be printed as text or compiled to an object file.

The **builder** writes instructions. It has a position, and each `build_*` call inserts an instruction there. `position_at_end(block)` moves the cursor to the end of a block.

Each kind of thing comes from a particular object:

| To get | Ask | Example |
| --- | --- | --- |
| a type | the context | `context.i32_type()` |
| a constant | its type | `i32_type.const_int(1, false)` |
| a function type | its return type | `return_type.fn_type(&parameter_types, false)` |
| a function | the module | `module.add_function(name, function_type, None)` |
| a basic block | the context | `context.append_basic_block(function, "block0")` |
| an instruction | the builder | `builder.build_int_add(lhs, rhs, "add")` |

The last argument of a `build_*` call is a name for the result, which makes the IR easier to read. If the name is already taken in that function, LLVM adds a number to it (e.g., `trap`, then `trap1`).

> [!NOTE]
> The builder folds constants. If both operands of `build_int_compare` are constants, it returns the answer and writes no instruction, so `1 < 2` shows up in the IR as `true`.

### Types

An LLVM integer type only has a width. `I32` and `U32` both become `i32`, and `Bool` becomes `i1`. Whether a value is signed is decided by the instruction that uses it: `sdiv` treats its operands as signed and `udiv` as unsigned. So when an operation depends on the sign, the lowerer has to ask the MIR's type, with `ty.is_signed(db)`.

| Operation | Signed | Unsigned |
| --- | --- | --- |
| `+`, `-`, `*` | `add`, `sub`, `mul` | same |
| `==`, `!=` | `icmp eq`, `icmp ne` | same |
| `<`, `<=`, `>`, `>=` | `icmp slt`, `sle`, `sgt`, `sge` | `icmp ult`, `ule`, `ugt`, `uge` |
| `div` | `sdiv`, then a correction | `udiv` |
| `mod` | `srem`, then a correction | `urem` |

`<` needs two versions because the same bits can mean different numbers. The 8 bits `11111111` are `-1` as an `I8` and `255` as a `U8`. Equality only asks whether the bits match, so one version is enough.

## MIR Lowering

The lowerer is the `MirLowerer` struct, and one is created for the whole program:

```rust
pub(crate) struct MirLowerer<'ctx, 'db> {
    db: &'db dyn crate::Db,
    context: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    functions: HashMap<Definition<'db>, FunctionValue<'ctx>>,

    // these are about the definition being lowered
    blocks: HashMap<BlockHandle, BasicBlock<'ctx>>,
    phi_nodes: HashMap<BlockHandle, Vec<PhiValue<'ctx>>>,
    values: HashMap<SsaValueHandle, BasicValueEnum<'ctx>>,
}
```

`values` maps each MIR value to its LLVM value. In `is_one`, it ends up as:

| MIR value | LLVM value |
| --- | --- |
| `v0` | `%0` |
| `v1` | the constant `1` |
| `v2` | `%compare` |

HIR lowering has to flatten a tree. The MIR is already flat, so MIR lowering is a loop over blocks, with a loop over instructions inside it.

### Lowering a Definition

Each definition becomes one LLVM function. A function can call one that comes later in the file or is in another file, and LLVM needs the callee to exist when the call is built. So `MirLowerer::lower` goes over the definitions twice.

First, `declare_definition` lowers each definition's parameter and return types, builds the function type from them, and adds the function to the module without a body. It records the function in `functions`, which is where a `call` finds its callee.

Functions in one module can't share a name, so `qualified_name` prefixes a definition's name with its module's path, and with its owners' names if it's nested:

| Definition | LLVM name |
| --- | --- |
| `main` in `app.bb` | `@app.main` |
| `helper`, nested in that `main` | `@app.main.helper` |
| `area` in `shapes/circle.bb` | `@shapes.circle.area` |

If two names are still the same (e.g., two blocks of one function each define a `helper`), LLVM adds a number to the second one.

Then, `lower_definition` fills in each body:

1. Fetch the definition's MIR body.
2. Clear `blocks`, `phi_nodes` and `values`, because handles restart at 0 in every body.
3. Map each parameter of the entry block to the matching parameter of the LLVM function.
4. Create an LLVM block for each MIR block, holding only its phi nodes (see [Block Parameters to Phi Nodes](#block-parameters-to-phi-nodes)).
5. For each MIR block, move the builder to the end of its LLVM block, and lower the MIR block's instructions in order.

### The Entry Point

The operating system starts a program by calling a function named `main`, and expects it to return the program's exit code as an `i32`. A blueberry `main` can also return `()`, which leaves no exit code. So `generate_entry_point` generates the real `main`, the program's **entry point**, which calls the one in the root file:

```llvm
define i32 @main() {
entry:
  call void @app.main()
  ret i32 0
}
```

If the blueberry `main` returns an `I32`, the entry point returns that instead of 0.

### Lowering an Instruction

Almost every instruction follows the same pattern. Look up its operands in `values`, build the LLVM instruction, and store the result in `values` for later instructions to use. For `==`, that comes down to:

```rust
let lhs = self.values[&lhs_handle].into_int_value();
let rhs = self.values[&rhs_handle].into_int_value();
let result = self
    .builder
    .build_int_compare(IntPredicate::EQ, lhs, rhs, "compare")
    .unwrap();
self.values.insert(result_handle, result.into());
```

`values` holds `BasicValueEnum`s, which can be any kind of LLVM value. `into_int_value()` says that this one is an integer, and panics if it isn't. `.into()` converts back the other way.

Two kinds of instructions skip part of the pattern. A literal has no operands, and becomes a constant. A `return` has no result, so it stores nothing.

### Trapping

LLVM leaves some operations undefined, which means it may assume they never happen and is free to do anything if they do. Dividing by zero is one. Blueberry stops the program instead, so the lowerer has to write the check itself, with `trap_if(condition)`.

The check needs a branch, and a branch ends its block. So `trap_if` creates two blocks: `trap`, which stops the program, and `continue`, where the rest of the code goes. It leaves the builder at the end of `continue`, so its caller can keep building as if nothing had happened.

Here is `a div b` on two `U32`s. The MIR has one block, and the LLVM IR has three:

```llvm
define i32 @math.divide(i32 %0, i32 %1) {
block0:
  %is_zero = icmp eq i32 %1, 0
  br i1 %is_zero, label %trap, label %continue

trap:
  call void @llvm.trap()
  unreachable

continue:
  %div = udiv i32 %0, %1
  ret i32 %div
}
```

`llvm.trap` is an **intrinsic**, a function that LLVM itself provides. Every LLVM block must end in a terminator, and `unreachable` is the one for a point that control never gets to.

### Overflow

`+`, `-` and `*` trap if the exact answer doesn't fit in the type. LLVM's own `add` wraps around, so `lower_checked_arithmetic` uses intrinsics that also report whether the answer fit. Here is `x + y` on two `I32`s:

```llvm
define i32 @math.add(i32 %0, i32 %1) {
block0:
  %checked = call { i32, i1 } @llvm.sadd.with.overflow.i32(i32 %0, i32 %1)
  %add = extractvalue { i32, i1 } %checked, 0
  %overflows = extractvalue { i32, i1 } %checked, 1
  br i1 %overflows, label %trap, label %continue

trap:
  call void @llvm.trap()
  unreachable

continue:
  ret i32 %add
}
```

The intrinsic returns a struct with the answer and an `i1` that says whether it overflowed. Its name starts with `s` for signed types and `u` for unsigned ones (e.g., `llvm.uadd.with.overflow`), because the same bits can overflow as one and not as the other. For 8 bits, 127 + 1 doesn't fit in an `I8`, but it fits in a `U8`.

Negation is lowered as `0 - x`, so it traps for the type's smallest number. For an `I8`, `-x` traps if `x` is -128. The literal `-128` is fine, because MIR construction turns a negated literal into a single `integer -128`, with nothing left to negate.

### Division

`div` rounds down (floor division), and `mod` gives the remainder that goes with it. There are three cases:

1. The divisor is 0, so the program traps.
2. The type is signed, the dividend is its smallest number and the divisor is -1, so the program traps. For an `I8`, `-128 div -1` would be 128, but the largest `I8` is 127.
3. Otherwise, there's an answer to compute.

In the third case, unsigned division needs nothing more than `udiv` or `urem`. Signed division needs a correction, because `sdiv` rounds toward zero. The two roundings differ only when the exact answer is negative and not whole:

| Division | Exact | `sdiv` | `div` |
| --- | --- | --- | --- |
| 7 by 2 | 3.5 | 3 | 3 |
| -6 by 2 | -3 | -3 | -3 |
| -7 by 2 | -3.5 | -3 | -4 |

`is_negative_fraction` detects that situation. The answer isn't whole if the remainder is nonzero, and in that case it's negative if the remainder and the divisor have different signs. The correction then subtracts 1 from the quotient for `div`, or adds the divisor to the remainder for `mod`. For -7 by 2, `srem` gives -1, and -1 + 2 = 1. That fits, since -4 * 2 + 1 = -7.

## Control Flow

### Jumps and Branches

A MIR `Jump` becomes `br label %target`, and a `ConditionalBranch` becomes `br i1 %condition, label %then, label %else`. A jump can target a block that comes later in the function, and LLVM needs the target to exist when the jump is built. So `lower_definition` creates all of a function's blocks first and records them in `blocks`, then goes back and fills them.

### Block Parameters to Phi Nodes

LLVM IR has no block parameters. It uses **phi nodes**, which say the same thing from the other end. In the MIR, each jump passes a value to its target. In LLVM IR, the target lists every block that can jump to it, with the value to use for each.

**Example**: 

For the following function:

```
func without_else(c: Bool) -> I32 {
    let mut x = 1;
    if c {
        x = 2;
    }
    x
}
```

In MIR:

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

```llvm
define i32 @math.without_else(i1 %0) {
block0:
  br i1 %0, label %block1, label %block2

block1:
  br label %block2

block2:
  %x = phi i32 [ 1, %block0 ], [ 2, %block1 ]
  ret i32 %x
}
```

`v3` became `%x`. The arguments `v1` and `v2` moved off the jumps and into the phi node, each paired with the block it came from. Reading the phi node aloud gives "1 if we came from `block0`, 2 if we came from `block1`".

The conversion takes three steps:

1. When creating the blocks, build an empty phi node for each parameter of every block except the entry block, map the parameter to it in `values`, and record it in `phi_nodes` under its block (`create_phi_nodes`). The entry block's parameters are the function's parameters, so they need none.
2. Lower every block. An instruction that uses a block parameter finds the phi node in `values`, like any other value.
3. For each jump, add its arguments to the target's phi nodes with `add_incoming`, along with the LLVM block the jump is in (`add_phi_operands`).

The phi nodes start out empty because of loops. A loop's body block gets one of its arguments from the back-edge, and that value doesn't exist until the body has been lowered.

Step 3 is easy to get wrong. `trap_if` splits blocks, so a MIR block can start in one LLVM block and end in another, and the phi node has to name the one that contains the jump. Suppose one branch of an `if` computes `a div b`:

```llvm
define i32 @math.divide_if(i1 %0, i32 %1, i32 %2) {
block0:
  br i1 %0, label %block1, label %block2

block1:
  %is_zero = icmp eq i32 %2, 0
  br i1 %is_zero, label %trap, label %continue

trap:
  call void @llvm.trap()
  unreachable

continue:
  %div = udiv i32 %1, %2
  br label %block3

block2:
  br label %block3

block3:
  %x = phi i32 [ %div, %continue ], [ 0, %block2 ]
  ret i32 %x
}
```

In the MIR, the division and its jump are both in `block1`. In LLVM IR, the jump is in `continue`, so writing `%block1` in the phi node would make the IR invalid. Calling `builder.get_insert_block()` when building the jump gives the right block.

> [!NOTE]
> Many LLVM tutorials never build phi nodes. They give each variable a stack slot (`alloca`), read and write it with `load` and `store`, and let LLVM's `mem2reg` pass convert the slots to SSA form. Our MIR is already in SSA form, so we can build the phi nodes directly.
