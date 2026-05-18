package com.example;

/**
 * A simple class with no rule violations — used to test false-positive absence.
 */
public class CleanMethod {

    public int add(int a, int b) {
        return a + b;
    }

    public String greet(String name) {
        return "Hello, " + name;
    }
}
