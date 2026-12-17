#include "gfx/canvas.hpp"
#include <stdexcept>

namespace app {

class AppError : public std::runtime_error {
public:
    using std::runtime_error::runtime_error;
};

class Application {
public:
    int run();
private:
    gfx::Window* window_;
    std::unique_ptr<gfx::Canvas> canvas_;
    void report(const AppError& e);
};

}  // namespace app

int main() { return 0; }
