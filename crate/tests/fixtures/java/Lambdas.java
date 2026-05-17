package com.example;

import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;

public class Lambdas {

    public List<Integer> doubleAll(List<Integer> input) {
        return input.stream()
                .map(x -> x * 2)
                .collect(Collectors.toList());
    }

    public List<String> filterAndSort(List<String> items) {
        return items.stream()
                .filter(s -> s != null && !s.isEmpty())
                .sorted((a, b) -> a.compareToIgnoreCase(b))
                .collect(Collectors.toList());
    }

    public Runnable makeRunnable(String message) {
        return () -> System.out.println(message);
    }

    public int sumWith(int[] arr) {
        return Arrays.stream(arr).reduce(0, Integer::sum);
    }
}
