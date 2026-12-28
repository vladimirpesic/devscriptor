const { render } = require('./classic');

const rates = { // [[constant rates]]
  find: function (country) { // [[function rates.find]]
    return country;
  },
  first(country) { // [[function rates.first]]
    return this.find(country); // [[calls rates.find]]
  },
  last: (country) => country, // [[function rates.last]]
};

module.exports = {
  describe(name) { // [[function describe]]
    return render(name); // [[calls render]]
  },
  rate: function (country) { // [[function rate]]
    rates.last(country); // [[calls rates.last; reads rates]]
    return rates.first(country); // [[calls rates.first; reads rates]]
  },
};
