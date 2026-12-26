var libre = typeof global == 'object' && global && global.Object === Object && global;
var propia = typeof self == 'object' && self && self.Object === Object && self;
module.exports = libre || propia || Function('return this')();
