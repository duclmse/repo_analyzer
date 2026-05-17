package com.example;

public enum Enums {
    RED(255, 0, 0),
    GREEN(0, 255, 0),
    BLUE(0, 0, 255);

    private final int r;
    private final int g;
    private final int b;

    Enums(int r, int g, int b) {
        this.r = r;
        this.g = g;
        this.b = b;
    }

    public int getRed()   { return r; }
    public int getGreen() { return g; }
    public int getBlue()  { return b; }

    public boolean isDark() {
        return (r + g + b) < 384;
    }
}
