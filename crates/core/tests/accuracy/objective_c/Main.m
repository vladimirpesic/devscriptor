#import "Cart.h"

void run(Cart *given, id<Payable> payable) { // [[function run]]
    computeTotal(10); // [[calls computeTotal]]
    Cart *basket = [[Cart alloc] init];
    [basket checkout]; // [[calls Cart.checkout]]
    [given validate]; // [[calls Cart.validate]]
    [[Cart create] validate]; // [[calls Cart.create; calls Cart.validate]]
    [payable pay]; // [[calls Payable.pay]]
    NSMutableArray *names = [NSMutableArray array];
    [names removeAllObjects];
    [[[names valueForKeyPath:@"@distinctUnionOfObjects.self.description"]
        sortedArrayUsingSelector:@selector(compare:)]
        componentsJoinedByString:@","];
}
