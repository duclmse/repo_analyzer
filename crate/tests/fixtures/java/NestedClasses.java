package com.example;

public class NestedClasses {
    private int value;

    public NestedClasses(int value) {
        this.value = value;
    }

    public int getValue() {
        return value;
    }

    public static class Inner {
        private String label;

        public Inner(String label) {
            this.label = label;
        }

        public String getLabel() {
            return label;
        }
    }

    public class NonStaticInner {
        public int outerValue() {
            return value;
        }
    }
}
