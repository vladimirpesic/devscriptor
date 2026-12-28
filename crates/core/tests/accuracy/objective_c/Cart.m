#import "Cart.h"

int computeTotal(int count) { // [[function computeTotal]]
    return count;
}

@implementation Base // [[class Base]]
- (NSString *)describe { // [[function Base.describe]]
    return @"base";
}
@end

@implementation Cart // [[class Cart]]
+ (Cart *)create { // [[function Cart.create]]
    return [[Cart alloc] init];
}

- (NSString *)checkout { // [[function Cart.checkout]]
    [self validate]; // [[calls Cart.validate]]
    [self pay]; // [[calls Cart.pay]]
    return [self describe]; // [[calls Base.describe]]
}

- (BOOL)validate { // [[function Cart.validate]]
    return YES;
}

- (int)pay { // [[function Cart.pay]]
    return 1;
}
@end
