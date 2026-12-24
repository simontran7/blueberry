- [ ] report constant cycles with salsa cycle handling, when adding const evaluation: `const A: I32 = B; const B: I32 = A;` is accepted today
- [ ] tracing GC for normal objects
- [ ] GC pointers
- [ ] Parameter modes
```
func length(ref p: Point) -> Float    // read-only borrow
func shift(ref mut p: Point)          // mutable borrow
func close(take f: File)              // move
func square(x: Int) -> Int            // copy
func countdown(mut n: Int)            // mutable local copy
```