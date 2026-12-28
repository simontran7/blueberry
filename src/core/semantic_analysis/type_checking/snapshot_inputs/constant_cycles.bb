// each refers to the other
const A: I32 = B;
const B: I32 = A;

// refers to itself
const ITSELF: I32 = ITSELF + 1;

// goes through a function
const THROUGH: I32 = helper();
func helper() -> I32 { THROUGH }

// goes through a recursive function
const LOOPING: I32 = looping(3);
func looping(n: I32) -> I32 { if n == 0 { LOOPING } else { looping(n - 1) } }

// fine: uses a cycle, but isn't in it
const OUTSIDE: I32 = A;

// fine: a recursive function
const FACTORIAL: I32 = factorial(5);
func factorial(n: I32) -> I32 { if n <= 1 { 1 } else { n * factorial(n - 1) } }

// fine: used twice
const ONE: I32 = 1;
const TWO: I32 = ONE + ONE;

func nested() -> I32 {
    const C: I32 = D;
    const D: I32 = C;
    C
}
