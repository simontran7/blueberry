func a() {}
func a() -> I32 { 1 }

const K: I32 = 1;
const K: Bool = true;

func p(x: I32, x: Bool) {}

func outer() {
    func inner() {}
    func inner() {}
}

// same name in different scopes: no error
func b() { func shared() {} }
func c() { func shared() {} }

// `let` shadowing: no error
func d() { let y = 1; let y = true; }

// a function and a constant share a namespace
func both() {}
const both: I32 = 1;
