# Variables
BINARY_NAME=scanexpress
INSTALL_PATH?=$(HOME)/.local/bin
DIST_DIR=dist

.PHONY: help run build test go-build go-install clean install uninstall all

# Default goal
.DEFAULT_GOAL := help

help:
	@echo "Available commands:"
	@echo "  make help        Show this help message"
	@echo "  make run         Run the old Go application"
	@echo "  make build       Build the Rust release binary"
	@echo "  make test        Run the Rust tests"
	@echo "  make go-build    Build the old Go binary"
	@echo "  make go-install  Install the old Go binary"
	@echo "  make clean       Clean the build directories"
	@echo "  make install     Install the Rust binary"
	@echo "                   Override install path: make install INSTALL_PATH=/path/to/install"
	@echo "  make uninstall   Uninstall the application"
	@echo "                   Specify install path if changed: make uninstall INSTALL_PATH=/path/to/install"
	@echo "  make all         Build the application (same as make build)"


all: build

# Run the application
run:
	@echo "Running application..."
	@go run main.go

# Build the Rust binary
build:
	cargo build --release --locked

# Run the Rust tests
test:
	cargo test --locked

# Build the old Go binary (removed at cut-over)
go-build:
	@echo "Building application..."
	@mkdir -p $(DIST_DIR) # Ensure dist directory exists
	@CGO_ENABLED=0 go build -ldflags='-w -s' -o $(DIST_DIR)/$(BINARY_NAME) main.go
	@echo "Binary built: $(DIST_DIR)/$(BINARY_NAME)"

# Clean the build directories
clean:
	@echo "Cleaning build directory..."
	@rm -rf $(DIST_DIR)
	@if command -v cargo >/dev/null; then cargo clean; fi
	@echo "Build directory cleaned."

# Install the Rust binary
install: build
	@install -d $(INSTALL_PATH)
	@install -m 755 target/release/$(BINARY_NAME) $(INSTALL_PATH)/$(BINARY_NAME)
	@echo "$(BINARY_NAME) installed successfully to $(INSTALL_PATH)/$(BINARY_NAME)."

# Install the old Go binary
go-install: go-build
	@echo "Installing $(BINARY_NAME) to $(INSTALL_PATH)..."
	@install -d $(INSTALL_PATH) # Ensure install directory exists
	@install -m 755 $(DIST_DIR)/$(BINARY_NAME) $(INSTALL_PATH)/$(BINARY_NAME)
	@echo "$(BINARY_NAME) installed successfully to $(INSTALL_PATH)/$(BINARY_NAME)."

# Uninstall the application
uninstall:
	@echo "Uninstalling $(BINARY_NAME) from $(INSTALL_PATH)..."
	@rm -f $(INSTALL_PATH)/$(BINARY_NAME)
	@echo "$(BINARY_NAME) uninstalled successfully from $(INSTALL_PATH)."
