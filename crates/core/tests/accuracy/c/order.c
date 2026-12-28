static const char *label(void) { // [[function label]]
    return "order";
}

int validate(void) { // [[function validate]]
    label(); // [[calls label@order]]
    return 1;
}
