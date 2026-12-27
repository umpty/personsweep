.PHONY: budgets
test: budgets
budgets:
	[ "$$(uname)" != Linux ] || cargo bench --locked
