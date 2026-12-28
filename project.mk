.PHONY: real accuracy

test: $(if $(and $(CI),$(filter Linux,$(shell uname))),real accuracy)

real:
	tests/real/run.sh $(DATABASES)

accuracy:
	tests/accuracy/run.sh $(COMPARED)

test: budgets
budgets:
	[ "$$(uname)" != Linux ] || cargo bench --locked
