#pragma once
#include "shape.hpp"

namespace gfx {

class Canvas {
public:
    void add(std::shared_ptr<Shape> s);
    void render() const;
    const Style& background() const;

    struct Layer {
        std::string name;
        bool visible = true;
    };
private:
    std::vector<std::shared_ptr<Shape>> shapes_;
    std::vector<Layer> layers_;
    Style background_{Color::Blue, 0};
    Registry<Shape> registry_;
};

class Window {
public:
    Window(int w, int h);
    ~Window();
    void show();
private:
    Canvas canvas_;
    Canvas* mirror_;
    int width_, height_;
};

}  // namespace gfx
