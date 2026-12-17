package com.acme.shop;

public class Book extends Product {
    private final String isbn;
    public Book(Long id, String isbn) { super(id, Category.BOOK); this.isbn = isbn; }
    @Override public double price() { return 12.5; }
    @Override public String describe() { return "Book " + isbn; }
}
