const LIMIT: I32 = 10;

func main() -> I32 {
    // calls a function that comes later
    limited(3)
}

func limited(x: I32) -> I32 {
    // nested, so its name is prefixed with its owner's
    func smaller(x: I32, y: I32) -> I32 {
        if x < y { x } else { y }
    }
    nothing();
    smaller(x, LIMIT)
}

func nothing() {}

func forever() -> Bottom {
    loop {}
}

func stuck() -> I32 {
    forever()
}

// no value of type `Bottom` exists, so this can never be called
func impossible(x: Bottom) -> I32 {
    x
}
