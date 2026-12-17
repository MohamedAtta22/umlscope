package com.acme.shop;

import java.util.List;

public abstract class Product implements Entity<Long>, Priced {
    protected final Long id;
    private final List<Review> reviews = new java.util.ArrayList<>();
    private Category category;

    protected Product(Long id, Category category) { this.id = id; this.category = category; }

    @Override public Long getId() { return id; }
    public abstract String describe();
    public void addReview(Review r) { reviews.add(r); }

    public enum Category { BOOK, TOY, FOOD }

    public record Review(String author, int stars) {}
}
