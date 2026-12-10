# Variables
BINARY_NAME=scanexpress
INSTALL_PATH?=$(HOME)/.local/bin

.PHONY: help run build test clean install uninstall all

# Default goal
.DEFAULT_GOAL := help

help:
	@echo "Available commands:"
	@echo "  make help        Show this help message"
	@echo "  make run         Build and run the application"
	@echo "  make build       Build the release binary"
	@echo "  make test        Run the tests"
	@echo "  make clean       Clean the build directory"
	@echo "  make install     Install the application"
	@echo "                   Override install path: make install INSTALL_PATH=/path/to/install"
	@echo "  make uninstall   Uninstall the application"
	@echo "                   Specify install path if changed: make uninstall INSTALL_PATH=/path/to/install"
	@echo "  make all         Build the application (same as make build)"


all: build

# Run the application
run:
	cargo run --release --locked

# Build the release binary
build:
	cargo build --release --locked

# Run the tests
test:
	cargo test --locked

# Clean the build directory
clean:
	cargo clean

# Install the application
install: build
	@install -d $(INSTALL_PATH)
	@install -m 755 target/release/$(BINARY_NAME) $(INSTALL_PATH)/$(BINARY_NAME)
	@echo "$(BINARY_NAME) installed successfully to $(INSTALL_PATH)/$(BINARY_NAME)."

# Uninstall the application
uninstall:
	@echo "Uninstalling $(BINARY_NAME) from $(INSTALL_PATH)..."
	@rm -f $(INSTALL_PATH)/$(BINARY_NAME)
	@echo "$(BINARY_NAME) uninstalled successfully from $(INSTALL_PATH)."
