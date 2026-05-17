package com.example;

public class EmptyCatch {

    public String readOrDefault(String path) {
        try {
            return java.nio.file.Files.readString(java.nio.file.Path.of(path));
        } catch (java.io.IOException e) {
            // intentionally swallowed
        }
        return "";
    }

    public int parseIntOrZero(String s) {
        try {
            return Integer.parseInt(s);
        } catch (NumberFormatException ignored) {
        }
        return 0;
    }
}
