func one(x: I32) -> I32 {
    x
}

func two(x: I32) -> I32 {
    x + x
}

func pick(c: Bool) -> I32 {
    let f = if c { one } else { two };
    f(5)
}
