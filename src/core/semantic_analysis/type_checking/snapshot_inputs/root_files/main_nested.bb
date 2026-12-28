func outer() -> I32 {
    // not the program's `main`, so it can have parameters
    func main(x: I32) -> Bool {
        x == 1
    }
    if main(1) { 1 } else { 0 }
}
