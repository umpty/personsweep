.PHONY: real accuracy mail

test: $(if $(and $(CI),$(filter Linux,$(shell uname))),real accuracy)

real:
	tests/real/run.sh $(DATABASES)

accuracy:
	tests/accuracy/run.sh $(COMPARED)

mail:
	tests/mail/run.sh
