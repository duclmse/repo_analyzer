package com.example;

// This file has intentional syntax errors — the parser must not panic.
public class MalformedPartial {

    public void incomplete(int x {   // missing closing paren
        return;
    }

    public int valid() {
        return 1;
    }

    // unexpected token below
    ??? garbage ???
}
