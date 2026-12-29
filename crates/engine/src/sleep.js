touched => {
  // A page can have fields with something in them from the start. Only what is different now counts.
  const changed = field => {
    if (field.matches("select")) {
      const options = [...field.options];
      const usual = options.some(option => option.defaultSelected)
        ? options.map(option => option.defaultSelected)
        : options.map((_, index) => !field.multiple && index === 0);
      return options.some((option, index) => option.selected !== usual[index]);
    }
    switch (field.type) {
      case "checkbox":
      case "radio":
        return field.checked !== field.defaultChecked;
      case "file":
        return field.files.length > 0;
      case "hidden":
      case "submit":
      case "button":
      case "reset":
      case "image":
        return false;
      default:
        return field.value !== field.defaultValue;
    }
  };
  const fields = [...document.querySelectorAll("input, textarea, select")];
  return touched && fields.some(changed) || document.fullscreenElement ? null : [scrollX, scrollY];
}
