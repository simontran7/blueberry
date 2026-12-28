func without_else(c: Bool) -> I32 {
    let mut x = 1;
    if c {
        x = 2;
    }
    x
}

// the division splits its block, so the phi node names the block that the jump ends up in
func trap_in_branch(c: Bool, x: U32, y: U32) -> U32 {
    if c { x div y } else { 0 }
}

func count_down(n: U32) -> U32 {
    let mut i = n;
    while i > 0 {
        i = i - 1;
    }
    i
}

func both(x: Bool, y: Bool) -> Bool {
    x and y
}
