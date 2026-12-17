package com.acme.shop;

public interface Priced {
    double price();
    default String currency() { return "EUR"; }
}
