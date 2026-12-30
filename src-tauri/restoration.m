#import <CoreML/CoreML.h>

// The model is retained for one render, including all overlapping chunks.
bool restoration_supported(void) {
    if (@available(macOS 13.0, *)) return true;
    return false;
}

void *restoration_open(const char *path) {
    @autoreleasepool {
        if (!restoration_supported()) return NULL;
        NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
        MLModelConfiguration *config = [MLModelConfiguration new];
        config.computeUnits = MLComputeUnitsCPUAndGPU;
        MLModel *model = [MLModel modelWithContentsOfURL:url configuration:config error:NULL];
        return (__bridge_retained void *)model;
    }
}

void restoration_close(void *model) {
    CFRelease(model);
}

// Both tensors are contiguous [batch, frequency, time, real/imaginary].
bool restoration_predict(void *handle, float *data, size_t count) {
    @autoreleasepool {
        MLModel *model = (__bridge MLModel *)handle;
        NSArray *shape = @[@1, @2049, @192, @2];
        MLMultiArray *input = [[MLMultiArray alloc] initWithShape:shape
            dataType:MLMultiArrayDataTypeFloat32 error:NULL];
        if (!input || (size_t)input.count != count || !data) return false;
        memcpy(input.dataPointer, data, count * sizeof(float));
        MLDictionaryFeatureProvider *provider = [[MLDictionaryFeatureProvider alloc]
            initWithDictionary:@{@"spectrum":input} error:NULL];
        if (!provider) return false;
        id<MLFeatureProvider> result = [model predictionFromFeatures:provider error:NULL];
        MLMultiArray *out = [result featureValueForName:@"restored"].multiArrayValue;
        if (!out || out.dataType != MLMultiArrayDataTypeFloat32 ||
            ![out.shape isEqualToArray:shape] ||
            ![out.strides isEqualToArray:input.strides]) return false;
        memcpy(data, out.dataPointer, count * sizeof(float));
        return true;
    }
}
