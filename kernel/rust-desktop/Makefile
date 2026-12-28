.PHONY: build run test
build:
	python3 -B build.py
run: build
	python3 -B launch.py --kernel build/kernel.elf --build-dir build --display 1
test: build
	python3 -B tests/desktop.py
