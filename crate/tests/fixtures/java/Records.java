package com.example;

import java.util.Objects;

public record Records(String name, int age) {

    // Compact canonical constructor
    public Records {
        Objects.requireNonNull(name, "name must not be null");
        if (age < 0) throw new IllegalArgumentException("age must be non-negative");
    }

    public boolean isAdult() {
        return age >= 18;
    }

    public Records withName(String newName) {
        return new Records(newName, age);
    }
}
