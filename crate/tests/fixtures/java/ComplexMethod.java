package com.example;

/**
 * Contains method18 with exactly 17 if-statements → cyclomatic complexity = 18.
 */
public class ComplexMethod {

    // cyclomatic = 17 if-statements + 1 base = 18
    public int method18(int a, int b, int c, int d) {
        int result = 0;
        if (a > 0)  result += 1;
        if (a > 1)  result += 2;
        if (a > 2)  result += 3;
        if (b > 0)  result += 4;
        if (b > 1)  result += 5;
        if (b > 2)  result += 6;
        if (c > 0)  result += 7;
        if (c > 1)  result += 8;
        if (c > 2)  result += 9;
        if (d > 0)  result += 10;
        if (d > 1)  result += 11;
        if (d > 2)  result += 12;
        if (a > b)  result += 13;
        if (b > c)  result += 14;
        if (c > d)  result += 15;
        if (a > c)  result += 16;
        if (b > d)  result += 17;
        return result;
    }

    public int simpleMethod() {
        return 42;
    }
}
