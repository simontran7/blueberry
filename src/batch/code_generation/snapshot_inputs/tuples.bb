func pair(x: I32, y: Bool) -> (I32, Bool) {
    (x, y)
}

// `()` isn't stored, so field 2 is at index 1
func skip_unit(t: (I32, (), Bool)) -> Bool {
    t.2
}

func set_nested(t: (I32, (I32, I32)), x: I32) -> (I32, (I32, I32)) {
    let mut u = t;
    u.1.0 = x;
    u
}
