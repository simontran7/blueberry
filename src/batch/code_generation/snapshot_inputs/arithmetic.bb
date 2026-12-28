func signed(x: I32, y: I32) -> I32 {
    x + y - x * y
}

func unsigned(x: U8, y: U8) -> U8 {
    x + y - x * y
}

func negate(x: I8) -> I8 {
    -x
}

// `128` alone doesn't fit in an `I8`
func smallest() -> I8 {
    -128
}

func largest() -> U64 {
    18446744073709551615
}
