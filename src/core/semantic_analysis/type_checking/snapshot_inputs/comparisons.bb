func helper() {}

func comparisons(a: I32, b: I32, c: Bool, pair: (I32, I32)) {
    a == b;
    c != true;
    c < true;
    5 >= a;

    // tuples and functions can't be compared
    pair == (1, 2);
    pair != pair;
    pair < pair;
    () == ();
    helper == helper;

    // reported once, for the tuple
    pair == 1;

    // the mistake is the missing name, so nothing else is reported
    missing == pair;

    // mismatched types
    a == pair;
    a == c;
}
