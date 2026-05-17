package com.example;

import java.util.List;
import java.util.Optional;

public class Generics<T extends Comparable<T>> {
    private T value;

    public Generics(T value) {
        this.value = value;
    }

    public T get() {
        return value;
    }

    public <U> Optional<U> transform(java.util.function.Function<T, U> fn) {
        return Optional.ofNullable(fn.apply(value));
    }

    public static <E extends Comparable<E>> E max(List<E> list) {
        return list.stream().max(Comparable::compareTo).orElseThrow();
    }
}
