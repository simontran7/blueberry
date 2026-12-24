
# Syntactic Analysis

## Concrete Syntax Trees

## Parser

TO WRITE

### Parsing Expression

Recursive descent works well for statements and declarations, but expressions are harder to get right: the parser must follow the language's **operator precedence** (which determines how tightly operators bind to their operands when multiple operators appear together) and **operator associativity** (which determines how operands are grouped when multiple operators of the same precedence level appear in sequence). For instance, consider the expression $8 - 4 - 2$: with left associativity, it becomes $(8 - 4) - 2 = 2$, but with right associativity, it becomes $8 - (4 - 2) = 6$. In programming languages, most arithmetic operators are left-associative (addition, subtraction, multiplication, division), while assignment and exponentiation are typically right-associative.

For expressions, we use **top-down operator precedence parsing**, also known as **Pratt parsing**.

Pratt parsing gives each operator an integer called a **binding power** for each side that takes an operand. The left binding power binds the operand on its left, and the right binding power binds the operand on its right. An infix operator has both, a prefix operator only has a right binding power, and a postfix operator only has a left one.

Operator precedence is encoded in the magnitude of binding powers: the higher the precedence, the higher the binding power. When an operand has operators on either side, it binds to the one with the higher binding power.

Chaining infix operators of equal precedence is ambiguous. In `a + b - c`, `b` sits between `+` and `-`, which have the same precedence: should `b` bind left, giving `(a + b) - c`, or right, giving `a + (b - c)`? Only infix operators have this problem. A prefix operator only has an operand on its right and a postfix operator only on its left, so two of them never compete for the same operand. Associativity settles it. Left-associative operators group from the left (`a + b - c` becomes `(a + b) - c`), and right-associative operators group from the right (`a ** b ** c` becomes `a ** (b ** c)`). Pratt parsing enforces this by giving each infix operator an asymmetric pair of binding powers. For a left-associative operator, the right binding power is set slightly higher than the left, pulling the contested operand toward the left operator. For a right-associative operator, the left binding power is set slightly higher, pulling the operand right.

The following depicts the relationship between operator precedence and binding power (from low to high) for the basic arithmetic operators:

```text
operator      precedence    associativity    left bp    right bp
──────────────────────────────────────────────────────────────
- (unary)     highest       N/A                -           6
**            high          right              5           4
*, /          high          left               3           4
+, -          low           left               1           2
= (assign)    lowest        right              1           0
```

Pratt parsing happens in `parse_expression()`, which boils down to this:

```text
func parse_expression(min_bp) {
    lhs = nud()

    while peek().left_bp > min_bp {
        operator = advance()
        rhs = parse_expression(operator.right_bp)
        lhs = InfixExprNode(operator, lhs, rhs)
    }

    return lhs
}
```

Intuitively, Pratt parsing builds an imaginary right-leaning spine for as long as each operator binds strictly tighter than the one before it (`peek().left_bp > min_bp`). When an operator breaks this increasing streak, the recursion unwinds back up the spine until it reaches the frame (and so the position in the tree) where that operator belongs.

`lhs = nud()` parses the first token, which has nothing to its left. `nud()` creates the nodes for literals, unary operations, grouped expressions, and so on.

The while loop builds the increasing streak of operators. If the current operator's left binding power is strictly greater than `min_bp`, we advance past the operator and recurse for its right-hand side, passing the operator's right binding power as the next `min_bp`.

```text
operator = advance()
rhs = parse_expression(operator.right_bp)
```

The condition checks the _left_ binding power because of how operands sit between operators. The parser reads tokens left to right, so each operand has an operator before it and an operator after it, and the two compete for it. The previous operator pulls with its right binding power and the current operator pulls with its left, so they face each other across the operand. `min_bp` carries the previous operator's right binding power into the recursive call, so `peek().left_bp > min_bp` asks: "does the current operator bind this operand more tightly than the previous one?"

When `peek().left_bp <= min_bp`, we return `lhs`. For a bare expression like a literal, we never recurse, so this returns the atom itself. For an infix expression, returning `lhs` pops a frame off the call stack and hands the subtree back to the parent frame, whose while loop then looks for where the next operator belongs. This unwinds up the right-leaning spine until a frame's `min_bp` is low enough to claim the operator. Everything the recursion built on the way down, every subtree handed back through those popped frames, becomes that operator's left child.

For example, here is how `a > b + c * d == e` is parsed:

```text
Frame 1: parse_expression(0)
peek(): `>`
min_bp: 0

Because peek().left_bp > min_bp, we recurse

   >
  / \
 a   ?
```

```text
Frame 2: parse_expression(`>`.right_bp)
peek(): `+`
min_bp: `>`.right_bp

Because peek().left_bp > min_bp, i.e., `+`.left_bp > `>`.right_bp we recurse

     +
    / \
   b   ?
```

```text
Frame 3: parse_expression(`+`.right_bp)
peek(): `*`
min_bp: `+`.right_bp

Because peek().left_bp > min_bp, i.e., `*`.left_bp > `+`.right_bp, we recurse

       *
      / \
     c   ?
```

```text
Frame 4: parse_expression(`*`.right_bp):
peek(): `==`
min_bp: `*`.right_bp

Because peek().left_bp < min_bp i.e., `==`.left_bp < `*`.right_bp, we return the following node and pop this frame

d
```

```text
Frame 3: parse_expression(`+`.right_bp)
peek(): `==` (now at `==` because of frame 4!)
min_bp: `+`.right_bp

Node is now:

       *
      / \
     c   d (leaf from frame 4)

Because peek().left_bp < min_bp i.e., `==`.left_bp < `+`.right_bp, we return the following node and pop this frame

       *
      / \
     c   d (leaf from frame 4)
```

```text
Frame 2: parse_expression(`>`.right_bp)
peek(): ==
min_bp: `>`.right_bp

Node is now:
     +
    / \
   b   *
      / \
     c   d

Because peek().left_bp < min_bp i.e., `==`.left_bp < `>`.right_bp, we return the following node and pop this frame

     +
    / \
   b   *
      / \
     c   d
```

```text
Frame 1: parse_expression(0)
peek(): `==`
min_bp: 0

Node is now:
   >
  / \
 a   +
    / \
   b   *
      / \
     c   d

And because peek().left_bp > min_bp i.e., `==`.left_bp > 0, we recurse

      ==
     /  \
    >    ?
   / \
  a   +
     / \
    b   *
       / \
      c   d
```

```text
Frame 5: parse_expression(`==`.right_bp)
peek(): `EOF`
min_bp: `==`.right_bp

`EOF` has no binding power, so we return the following node and pop this frame

e
```

```text
Frame 1: parse_expression(0)
peek(): `EOF`
min_bp: 0

Node is now:
      ==
     /  \
    >    e
   / \
  a   +
     / \
    b   *
       / \
      c   d

`EOF` has no binding power, so the while loop exits. Return the following node and pop this frame

      ==
     /  \
    >    e
   / \
  a   +
     / \
    b   *
       / \
      c   d
```

The first call is `parse_expression(0)`. `0` is the lowest binding power, so every operator passes the `peek().left_bp > 0` check, and the outermost frame can consume any operator it meets.

> [!NOTE]
> The loop is a `while` so that after a recursive call returns, the frame checks again whether the next operator passes `peek().left_bp > min_bp`. With an `if`, each frame could only claim one operator before returning, and an operator that unwinds back to that frame's precedence level would be dropped.

> [!NOTE]
> Pratt parsing is close to precedence climbing and to the shunting yard algorithm. Precedence climbing uses a precedence table where Pratt parsing uses explicit binding powers. The shunting yard algorithm keeps an explicit stack, where Pratt parsing uses the call stack.