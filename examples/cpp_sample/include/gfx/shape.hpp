#pragma once
#include <string>
#include <vector>
#include <memory>

namespace gfx {

struct Point { double x = 0, y = 0; };

enum class Color { Red, Green, Blue };

class Style {
public:
    Style(Color c, double width);
    Color color() const { return color_; }
private:
    Color color_;
    double width_;
};

/// Abstract drawable.
class Drawable {
public:
    virtual ~Drawable() = default;
    virtual void draw(class Canvas& canvas) const = 0;
};

class Shape : public Drawable {
public:
    explicit Shape(const std::string& name);
    virtual double area() const = 0;
    const std::string& name() const { return name_; }
    static int instances();
protected:
    Point origin_;
    Style style_{Color::Red, 1.0};
private:
    std::string name_;
    static int count_;
};

class Circle final : public Shape {
public:
    Circle(double r);
    double area() const override;
    void draw(Canvas& canvas) const override;
private:
    double radius_;
};

class Rect : public Shape {
public:
    Rect(double w, double h);
    double area() const override { return w_ * h_; }
    void draw(Canvas& canvas) const override;
private:
    double w_, h_;
};

class Square : public Rect {
public:
    explicit Square(double side) : Rect(side, side) {}
};

template <typename T>
class Registry {
public:
    void add(T* item);
    std::vector<T*> items_;
};

}  // namespace gfx
