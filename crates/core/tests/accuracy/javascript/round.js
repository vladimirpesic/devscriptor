function half(value) { // [[function half]]
  return value / 2;
}

module.exports = half;
module.exports.up = function (value) { // [[function up]]
  return value + 1;
};
